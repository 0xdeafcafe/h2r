//! Install targets and their connection. A game on another computer uses
//! the session chooser and can never become an install or Play target.

use dear_imgui_rs::Ui;

use super::{Devices, PICKS, said};
use crate::app::device_hub::{Hub, told};
use crate::app::shell::LinkPage;
use crate::app::Action;
use crate::devices::{Ask, Board, Device, Holds, Live, Met, Need, Reach, Stage};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::device::{DeviceRow, DeviceRowDetails, Model};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::form;
use crate::ui::kit::pane::{PaneHit, Pin, Title};
use crate::ui::kit::row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch;
use crate::ui::kit::{tokens as t, words};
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

fn connection(device: &Device) -> String {
    match device.reach {
        Reach::Usb => "USB".into(),
        Reach::Network => "Network".into(),
        _ => told::here_is(device),
    }
}

fn says(hub: &Hub, device: &Device) -> (String, Option<f32>) {
    match (hub.board.run(&device.id), hub.board.live(&device.id)) {
        (Some(run), _) if run.failed() => ("Couldn't start".into(), None),
        (Some(run), _) => (told::doing(run), Some(told::share(run))),
        (_, Some(live)) if live.paused => (format!("Paused at {}", told::clock(live.for_s)), None),
        (_, Some(live)) if !live.plays.is_empty() => (format!("Playing {}", live.plays), None),
        (_, Some(_)) => ("Running".into(), None),
        _ if device.never.is_some() => ("Unavailable".into(), None),
        _ => {
            let joins = hub.board.joins(&device.id).and_then(|j| told::joins(j, device.reach));
            (joins.map_or_else(|| connection(device), str::to_owned), None)
        }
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
        // Beside the part pressed, or the one whose key it is.
        let place = touch::pressed_here(cx.ui).or(cx.studio.play.connection_place());
        cx.studio.play.open_connection(place);
    }
}

fn computers(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let play = &cx.studio.play.play;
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
        let on = row.show(ui, &cx.studio.fonts, cx.focused);
        cx.studio.play.connection_from(on.rect());
        if on.clicked && stand_in.is_none() {
            other_computer(cx);
        }
    } else {
        let does = "Lists the games that can be connected to, and lets go of the one that is";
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
        let has_connection = !self.connection_shut && self.connection_device(&cx.app.devices).is_some();
        // The Devices band's title is supplied by the dock above this body.
        // The lower Connection view needs room even when the window shrinks.
        let cards = if has_connection && self.connection_folded {
            dock.cut(Edge::Top, Len::Is((area.height() - size::PANE_TITLE - size::PANE_GAP).max(0.0)))
        } else if has_connection {
            dock.cut(Edge::Top, Len::Part { share: 0.6, least: size::PANE_TOOLS, most: size::DEVICE_LIST_HEIGHT - size::PANE_TITLE })
        } else {
            area
        };
        cards.scroll(ui, "##devices-list", |column| {
            column.put(|_| self.add(cx));
            column.put(|width| self.cards(cx, width));
            column.put(|_| {
                let count = usize::from(cx.app.devices.tour.is_some()
                    || cx.studio.play.play.endpoint().is_some_and(|endpoint| matches!(endpoint, agent_proto::Endpoint::Lab { .. })));
                let count = if count > 0 { count.to_string() } else { String::new() };
                if fold_band(ui, "devices-other-computers", "Other computers", &count, &mut self.computers_folded) {
                    computers(cx);
                }
            });
            column.put(|_| self.blind(cx));
        });
        if has_connection {
            dock.cut(Edge::Top, Len::Is(size::PANE_GAP));
            dock.top(size::PANE_TITLE, |area| self.connection_title(cx, area.width()));
            if !self.connection_folded && !self.connection_shut {
                dock.rest().scroll(ui, "##devices-connection", |column| { column.put(|_| self.connection(cx)); });
            }
        }
    }

    fn connection_title(&mut self, cx: &mut Cx<'_, '_>, width: f32) {
        let ui = cx.ui;
        let title = Title {
            id: "devices-connection", words: "Connection", focused: false,
            pin: if self.connection_folded { Pin::Keep } else { Pin::Hide },
            menu: true, closes: true, moves: false, fills: false, key: Bound::None,
        };
        let popup = "##devices-connection-menu";
        match title.show(ui, width) {
            Some(PaneHit::Menu) => menu::open_below(ui, popup, false),
            Some(PaneHit::Close) => self.connection_shut = true,
            Some(PaneHit::Pin) => self.connection_folded = !self.connection_folded,
            _ => {}
        }
        if let Some(_menu) = menu::popup(ui, popup) {
            let words = if self.connection_folded { "Keep open" } else { "Hide" };
            if MenuRow::new("connection-hide", words).does("Shows or hides the connection details").show(ui) {
                self.connection_folded = !self.connection_folded;
            }
            if MenuRow::new("connection-close", "Close").does("Closes Connection. The Devices toolbar opens it again").show(ui) {
                self.connection_shut = true;
            }
        }
    }

    fn cards(&mut self, cx: &mut Cx<'_, '_>, width: f32) {
        let ui = cx.ui;
        let hub = &cx.app.devices;
        let shown = self.connection_device(hub).map(|d| d.id.as_str());
        let here = hub.board.devices.iter().filter(|d| !away(d)).count();
        let mut picked = None;
        let sections = [
            ("devices-here", "Devices here", 0..here, &mut self.here_folded),
            ("devices-away", "Not here", here..hub.board.devices.len(), &mut self.away_folded),
        ];
        let devices: Vec<_> = ordered(&hub.board).collect();
        for (id, name, range, folded) in sections {
            if range.is_empty() { continue; }
            if fold_band(ui, id, name, &range.len().to_string(), folded) {
                for n in range {
                    if let Some(action) = device_row(cx, hub, devices[n], shown, n, width) {
                        picked = Some(((*devices[n]).clone(), action));
                    }
                }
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
        if let Some(id) = setup.device.as_ref().or(setup.about.as_ref()) {
            return hub.board.device(id);
        }
        // Setup only confirms an ID at the last step. Never guess between
        // two devices of the same kind while the checks run.
        let mut candidates = hub.board.devices.iter().filter(|d| d.kind == setup.kind && !matches!(d.reach, Reach::Away(_)));
        let first = candidates.next()?;
        candidates.next().is_none().then_some(first)
    }
}

fn device_row(cx: &Cx<'_, '_>, hub: &Hub, device: &Device, shown: Option<&str>, n: usize, width: f32) -> Option<Pick> {
    let ui = cx.ui;
    let (status, progress) = says(hub, device);
    let note = match hub.board.live(&device.id) {
        Some(Live { follows: Some(follows), plays, .. }) => {
            format!("{}. {plays}. {}: {}", told::model(device), follows.words(), follows.now)
        }
        Some(Live {
            stopped: Some(why),
            plays,
            ..
        }) => {
            format!(
                "{}. {plays}. {}. {}",
                told::model(device),
                why.what,
                why.todo
            )
        }
        Some(live) => format!("{}. {} · {}", told::model(device), live.plays, told::clock(live.for_s)),
        None => match hub.board.joins(&device.id).and_then(told::joins_help) {
            Some(why) => format!("{}. {why}", told::model(device)),
            None => format!("{}. {}. {}", told::model(device), told::here_is(device), told::holds(&device.holds)),
        },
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
    if let Some(_menu) = menu::context(ui, &id, &on)
        && let Some(action) = commands(ui, hub, device)
    {
        return Some(action);
    }
    (on.clicked || on.return_pressed(ui)).then_some(Pick::Show)
}

impl Devices {
    fn connection(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let hub = &cx.app.devices;
        let Some(device) = self.connection_device(hub) else { return };
        let width = ui.content_region_avail()[0];
        // At rest the selected model and connection are in the document.
        if self.adding || self.watching(cx.app, device) || self.performance(cx.app, device) {
            if crate::ui::kit::view_head::page_section(ui, "device-connection", &device.name, None, true) {
                facts_of(ui, device, self.adding.then_some(&hub.board));
            }
        } else if let Holds::Game { at: Some(at), .. } = &device.holds {
            edge_fact(ui, "Last install", &told::ago(*at));
        }
        previous_times(ui, &hub.board, &device.id, &mut self.timings_folded);
        if self.adding {
            return;
        }
        crate::ui::kit::pane::inset(ui, width, |_| bar::action_group(ui, |bar| {
            if bar.show(Button::new("devices-details", "Details…", "Shows or hides build and install options").key(Bound::Own("D"))) {
                self.details.toggle();
            }
            let off = (!self.command_available(cx.app)).then_some("No build command yet");
            if bar.show(Button::new("devices-command", "Command", "Shows what the last build command said").off(off)) {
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
            } else {
                (Icon::Add, "Add a device…", "Shows how to set up a device, one step at a time")
            };
            let button = Button::new("devices-add", words, does).icon(icon).key(Bound::Own("A")).tone(Tone::Link);
            if bar::centred(ui, size::button(), || button.show(ui)) {
                self.adding = choosing || !self.adding;
                // Another device is added from its kinds, whatever is under way.
                if self.adding && cx.app.devices.board.set_up.is_some() {
                    self.ask(cx.app, "", &Ask::LeaveSetUp);
                }
            }
            if self.connection_shut && self.connection_device(&cx.app.devices).is_some() {
                bar::next(ui);
                if Tool::new("devices-connection-open", Icon::Link, "Connection", "Shows the picked device’s connection details").show(ui) {
                    self.connection_shut = false;
                    self.connection_folded = false;
                }
            }
        });
        if looking || choosing {
            let waiting = looking || (!cx.app.devices.board.looked && self.refused.is_none());
            let message = if waiting { "Looking for devices…" } else { "No devices found" };
            said(ui, None, message);
        }
    }
}

/// A short fact with a label at the near edge and a value at the far edge.
pub(super) fn edge_fact(ui: &Ui, label: &str, value: &str) {
    edge_fact_status(ui, label, value, false, t::TEXT);
}

pub(super) fn edge_fact_status(ui: &Ui, label: &str, value: &str, done: bool, ink: [f32; 4]) {
    layout::column(ui, |column| {
        column.band(size::PROPERTY, |row| {
            let row = row.pad(Pad::sides(space::EDGE, 0.0));
            let lead = if done { size::ICON + space::icon() } else { 0.0 };
            let label_w = ui.calc_text_size(label)[0].ceil().min(row.width() * 0.5);
            let value = words::fit(ui, value, (row.width() - label_w - space::WORD - lead).max(0.0));
            let measured = ui.calc_text_size(&value);
            let mut cells = Dock::new(ui, row);
            cells.gap(space::WORD).right(Len::Is(measured[0].ceil()), |cell| {
                cell.stick(Stick::Right, measured).draw(ui, |_| words::coloured(ui, ink, &value));
            });
            if done && !value.is_empty() {
                cells.gap(space::icon()).right(Len::Is(size::ICON), |cell| {
                    cell.stick(Stick::Centre, [size::ICON; 2]).draw(ui, |icon| {
                        crate::ui::kit::icon::draw_at(ui, Icon::Done, icon.corners().0, size::ICON, 1.0);
                    });
                });
            }
            cells.fill(|cell| {
                let label = words::fit(ui, label, cell.width());
                cell.stick(Stick::Left, ui.calc_text_size(&label)).draw(ui, |_| words::coloured(ui, t::LABEL, &label));
            });
        });
    });
}

/// Fold a list at its own row pitch without adding a form rail or inset.
pub(super) fn fold_band(ui: &Ui, id: &str, label: &str, note: &str, folded: &mut bool) -> bool {
    let mut open = !*folded;
    row::Rows::default().within(ui, || form::band(ui, id, label, note, &mut open));
    *folded = !open;
    open
}

fn facts_of(ui: &Ui, device: &Device, board: Option<&Board>) {
    edge_fact(ui, "Model", model(device));
    if !device.os.is_empty() {
        edge_fact(ui, "System", &device.os);
    }
    edge_fact(ui, "Connection", &connection(device));
    if let Some(setup) = board.and_then(|board| board.set_up.as_ref()) {
        let met = |need| setup.needs.iter().find(|(of, _)| *of == need).map(|(_, met)| met);
        for (need, label, value) in [(Need::Trust, "Trusted", "Yes"), (Need::DeveloperMode, "Developer Mode", "On")] {
            if matches!(met(need), Some(Met::Yes(_))) {
                edge_fact_status(ui, label, value, true, t::TEXT);
            }
        }
        if crate::ui::kit::view_head::page_section(ui, "device-connection-this-mac", "This Mac", None, true) {
            if let (true, Some(Met::Yes(version))) = (setup.kind.apple(), met(Need::Tools)) {
                edge_fact(ui, "Xcode", version);
            }
            if let Some(signing) = met(Need::Signing) {
                edge_fact(ui, "Signing team", if matches!(signing, Met::Yes(_)) { "Chosen" } else { "To choose" });
            }
        }
    } else {
        let game = match &device.holds {
            Holds::Unknown => "Not checked",
            Holds::Nothing => "Not installed",
            Holds::Game { current: true, .. } => "Up to date",
            Holds::Game { .. } => "Older than here",
        };
        edge_fact(ui, "Game", game);
        if let Holds::Game { at: Some(at), .. } = &device.holds {
            edge_fact(ui, "Last install", &told::ago(*at));
        }
    }
}

/// A step remembers the last time it ran, which need not have been on the
/// last successful install. Only total a group if every step was measured.
fn previous_times(ui: &Ui, board: &Board, id: &str, folded: &mut bool) {
    let seconds = |stage| {
        let kept = board.timings.get(id).and_then(|times| times.iter().find(|(of, _)| *of == stage).map(|(_, time)| *time));
        kept.or_else(|| board.run(id)?.steps.iter().find(|step| step.stage == stage)?.last_s)
    };
    let others: Option<f32> = Stage::ALL.into_iter().filter(|stage| !matches!(stage, Stage::Build | Stage::Install)).map(seconds).sum();
    let rows = [("Build", seconds(Stage::Build)), ("Install", seconds(Stage::Install)), ("Other steps", others)];
    if rows.iter().any(|(_, time)| time.is_some()) {
        let total: Option<f32> = rows.iter().map(|(_, time)| *time).sum();
        let total = total.map(elapsed).unwrap_or_default();
        if fold_band(ui, "device-install-timings", "Last install", &total, folded) {
            for (name, time) in rows {
                if let Some(s) = time {
                    edge_fact(ui, name, &elapsed(s));
                }
            }
        }
    }
}

fn elapsed(seconds: f32) -> String {
    let seconds = seconds.round() as u64;
    if seconds >= 60 {
        format!("{} min {} s", seconds / 60, seconds % 60)
    } else {
        format!("{seconds} s")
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
