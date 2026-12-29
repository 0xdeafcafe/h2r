//! The set-up of a device: the kinds there are, and for one of them what it
//! needs, a step at a time. A step ticks itself off when it is seen to be
//! done; one that can't be seen from here is the person's to say.

use std::time::Instant;

use dear_imgui_rs::Ui;
use crate::ui::kit::bar::End;
use crate::ui::kit::button::Tool;
use crate::ui::kit::lines::{self, Pick};
use crate::ui::kit::tips::Bound;
use crate::ui::kit::words;

use super::{Devices, PAD, list};
use crate::app::device_hub::told;
use crate::devices::{Ask, Code, Kind, Met, Need, SetUp};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::device::Model;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{TextField, returned};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Len, Pad, Stick};
use crate::ui::kit::start::{self, STEP_WORDS, Stage};
use crate::ui::kit::things::Banner;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{self, tight};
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
        Met::Asks(_) => "Waiting for the code",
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

fn check_name(need: Need, kind: Kind) -> &'static str {
    match (need, kind) {
        (Need::Connect, Kind::Phone) => "Connect the phone",
        (Need::Connect, Kind::Tablet) => "Connect the tablet",
        (Need::Trust, Kind::Phone | Kind::Tablet | Kind::AppleTv) => "Trust this Mac",
        (Need::Signing, _) => "Choose a signing team",
        (Need::Link, Kind::Phone | Kind::Tablet | Kind::AppleTv) => "Allow this Mac to follow the game",
        _ => told::need(need, kind),
    }
}

fn check_value(need: Need, met: &Met, current: bool) -> String {
    match met {
        Met::Yes(_) if need == Need::Trust => "Confirmed".into(),
        Met::Yes(_) if need == Need::DeveloperMode => "On".into(),
        Met::Yes(_) if need == Need::Connect => "Connected".into(),
        Met::Yes(_) if need == Need::PairCode => "Paired".into(),
        Met::Yes(_) if need == Need::Signing => "Team chosen".into(),
        Met::Yes(_) if need == Need::Link => "Allowed".into(),
        Met::Yes(_) if need == Need::Disc => "Chosen".into(),
        Met::Yes(_) if need != Need::Tools => "Done".into(),
        Met::No | Met::Unseen if !current => "Waiting".into(),
        Met::Yes(_) => told::met(met),
        _ => outcome(met).into(),
    }
}

fn check_band(ui: &Ui, id: &str, name: &str, note: &str) -> bool {
    let key = ui.get_id(id);
    let mut open = ui.with_current_state_storage(|state| state.get_bool(key, true));
    if form::band(ui, id, name, note, &mut open) {
        ui.with_current_state_storage(|mut state| state.set_bool(key, open));
    }
    open
}

fn step_note(now: &SetUp, need: Need) -> String {
    now.needs.iter().position(|(which, _)| *which == need).map_or_else(String::new, |n| format!("Step {}", n + 1))
}

impl State {
    /// What was typed is not kept for the next one.
    pub(super) fn forget(&mut self) {
        self.typed.clear();
    }

    // Keep only transitions between fixed labels. Tool output and typed
    // values must never become part of this history or its clipboard text.
    pub(super) fn observe(&mut self, now: &SetUp) {
        if self.kind != Some(now.kind) {
            *self = Self { kind: Some(now.kind), root: crate::device_build::checkout().ok(), ..Self::default() };
        }
        let elapsed = self.began.get_or_insert_with(Instant::now).elapsed().as_secs_f32();
        let states: Vec<_> = now.needs.iter().map(|(need, met)| (*need, outcome(met))).collect();
        if self.before.is_empty() {
            self.changes.push((told::clock(elapsed), format!("Setup · Checking {}", now.kind.words())));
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
    let guides = [
        ("connect-phone", "iPhone or iPad", "Connect it by USB, unlock it and tap Trust when asked.", apple),
        ("connect-tv", "Apple TV", "Join the same network and open Settings > Remotes and Devices > Remote App and Devices. Leave that page open.", apple),
        ("connect-quest", "Quest", "Connect it by USB and put it on to see the prompts.", true),
        ("connect-xbox", "Xbox", "Open Dev Home on the console and find its network address.", true),
    ];
    layout::column(ui, |column| {
        column.space(space::EDGE);
        for (id, name, about, available) in guides {
            if available && column.put(|_| crate::ui::kit::view_head::page_section(ui, id, name, None, true)) {
                column.inset(Pad::sides(space::EDGE, space::GROUP), |column| {
                    column.put(|room| paragraph(ui, about, t::DIM, room));
                });
            }
        }
    });
}

/// Representative Apple models for the device types, only as pictures. A
/// connected device supplies its own model code. The loader reads the Mac's
/// current device artwork, and uses the maker's mark when it has none.
fn example_code(kind: Kind) -> &'static str {
    match kind {
        Kind::Phone => "iPhone17,1",
        Kind::Tablet => "iPad14,3",
        Kind::AppleTv => "AppleTV14,1",
        Kind::Quest | Kind::Xbox => "",
    }
}

fn kind_card(cx: &Cx<'_, '_>, kind: Kind, tile: Area) -> bool {
    let ui = cx.ui;
    let has_machine = cx.app.devices.has_machine();
    let off = told::kind_off(kind, host_shell::host()).or_else(|| (!has_machine).then(|| "Device setup is unavailable here".into()));
    let note = match (has_machine, off.is_some(), kind) {
        (false, _, _) => "Setup unavailable",
        (_, true, _) => "Needs a Mac",
        (_, _, Kind::Phone | Kind::Tablet) => "Touch or controller",
        (_, _, Kind::AppleTv) => "Controller",
        (_, _, Kind::Quest) => "Standalone VR",
        (_, _, Kind::Xbox) => "Series X or S",
    };
    let id = format!("device-kind-{}", kind.key());
    let tip = Tip::new(kind.words(), "Start setup for this device").note(note);
    let on = {
        let _off = touch::disabled::off(ui, off.as_deref());
        touch::touch(ui, &touch::label(kind.words(), &id), tile.size(), &tip)
    };
    let fill = if off.is_some() { t::PANE } else { on.ease(t::PANE, t::FIELD_HOVER, t::BUTTON_PRESS) };
    let side = size::VALUE_ROW_INLINE;
    let mut dock = Dock::new(ui, tile.paint(fill).pad(Pad::all(space::EDGE)));
    // Clip labels to this tile while leaving the exact model artwork framed.
    dock.top(side, |area| {
        let plate = area.stick(Stick::Top, [side; 2]);
        Model::new(kind, example_code(kind)).plate(ui, &cx.studio.fonts, plate.corners().0, plate.size(), if off.is_none() { 1.0 } else { 0.7 });
    });
    dock.fill(|area| {
        layout::column_wide(ui, area.width(), |column| {
            column.band(size::ROW, |area| card_line(ui, area, kind.words(), if off.is_none() { t::TEXT } else { t::DIM }));
            column.band(size::ROW, |area| card_line(ui, area, note, t::DIM));
        });
    });
    on.ring(ui, &crate::theme::paint(), false);
    on.clicked
}

fn card_line(ui: &Ui, area: Area, label: &str, ink: [f32; 4]) {
    let label = words::fit(ui, label, area.width());
    let [width, height] = ui.calc_text_size(&label);
    area.stick(Stick::Centre, [width.ceil(), height]).draw(ui, |_| words::coloured(ui, ink, label));
}

impl Devices {
    pub(super) fn checks(&mut self, cx: &Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(now) = &cx.app.devices.board.set_up else {
            super::said(ui, None, "Pick a kind of device to see what it needs.");
            return;
        };
        let next = now.next();
        if check_band(ui, "setup-pairing", "Pairing", "") {
            tight(ui, || {
                for (need, met) in now.needs.iter().filter(|(need, _)| *need != Need::Tools) {
                    let name = match *need {
                        Need::Connect if matches!(now.kind, Kind::Phone | Kind::Tablet | Kind::Quest) => "Cable",
                        Need::Signing => "Signing",
                        Need::Disc => "Disc",
                        other => label(other),
                    };
                    let current = next == Some(*need);
                    let value = if current && *need == Need::Signing {
                        self.details.team_count(now.kind).map(|n| format!("{n} of 10 characters"))
                    } else {
                        None
                    };
                    let done = matches!(met, Met::Yes(_));
                    if let Some(value) = value {
                        list::edge_fact_status(ui, name, &value, false, t::GOLD);
                    } else {
                        list::edge_fact_status(ui, name, &check_value(*need, met, current), done, t::TEXT);
                    }
                }
            });
        }
        let tools = now.needs.iter().find(|(need, _)| *need == Need::Tools).map(|(_, met)| met);
        if now.kind.apple() && check_band(ui, "setup-signing-check", "Signing on this Mac", "") {
            if let Some(met) = tools.filter(|met| !matches!(met, Met::Yes(_))) {
                list::edge_fact_status(ui, "Xcode", &check_value(Need::Tools, met, next == Some(Need::Tools)), false, t::TEXT);
            }
            self.details.signing_checks(cx, self.setup.root.clone());
        }
        if !now.kind.apple() && let Some(met) = tools {
            list::edge_fact_status(ui, "Build tools", &check_value(Need::Tools, met, next == Some(Need::Tools)), matches!(met, Met::Yes(_)), t::TEXT);
        }
        let access = step_note(now, Need::Link);
        if !access.is_empty() && check_band(ui, "setup-access", "Game access", &access) {
            let words = if now.kind.apple() {
                "This Mac will ask to send levels, read the log and stop the game. Forgetting the device revokes access."
            } else {
                "This computer will ask to send levels, read the log and stop the game. Forgetting the device revokes access."
            };
            super::said(ui, None, words);
        }
        let disc = step_note(now, Need::Disc);
        if check_band(ui, "setup-discs", "Disc images", &disc) {
            super::content::defaults(ui, cx.app.devices.sends(now.kind), self.setup.root.as_deref(), cx.app.play_disc().as_deref());
            let note = if disc.is_empty() {
                "The project looks for disc/halo2.iso.".into()
            } else {
                format!("The project looks for disc/halo2.iso. You can choose a different image in {}.", disc.to_lowercase())
            };
            super::said(ui, None, &note);
        }
    }

    pub(super) fn setup_tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let other = Button::new("device-setup-other", "Another kind…", "Goes back to the kinds of device");
        let choosing = cx.app.devices.board.set_up.as_ref().is_some_and(|setup| setup.device.is_none());
        bar::ends(ui, cx.room[0], if choosing { other.natural(ui) } else { 0.0 }, |end| match end {
            End::Left => {
                bar::action_group_spaced(ui, space::icon(), |row| {
                    row.item(size::ICON, |ui| {
                        let at = Area::here(ui, [size::ICON, size::TOOL])
                            .stick(Stick::Centre, [size::ICON; 2]).corners().0;
                        crate::ui::kit::icon::draw_at(ui, Icon::Device, at, size::ICON, 1.0);
                        ui.dummy([size::ICON, size::TOOL]);
                    });
                    row.item(ui.calc_text_size("Set up a device")[0].ceil(), |ui| bar::said(ui, "Set up a device"));
                });
                self.command_stop(cx);
            }
            End::Right if choosing => {
                if bar::centred(ui, size::BUTTON, || other.show(ui)) {
                    self.ask(cx.app, "", &Ask::LeaveSetUp);
                }
            }
            End::Right => {}
        });
    }

    pub(super) fn setup_log(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        let tour_log = cx.app.devices.tour.as_ref().map(|tour| tour.setup_log).filter(|log| !log.is_empty());
        let tour_log = tour_log.map(|log| log.iter().map(|&(time, words)| (time.to_owned(), words.to_owned())).collect::<Vec<_>>());
        let changes = tour_log.as_ref().unwrap_or(&self.setup.changes);
        let pick = &mut self.setup.pick;
        let mut copy = pick.keys(ui, cx.focused);
        dock.top(size::TABLE_ROW, |area| {
            lines::setup_head(ui, area.width(), size::TOOL, ["Time", "Source", "Message"]);
            area.pad(Pad::sides(space::EDGE, 0.0)).stick(Stick::Right, [size::TOOL, size::TOOL]).draw(ui, |_| {
                let name = pick.copy_words(changes.len(), "Copy setup history");
                copy |= Tool::new("setup-copy", Icon::Copy, &name, "Copies check names, times and outcomes")
                    .off(changes.is_empty().then_some("No checks yet")).key(Bound::Own("Cmd+C")).show(ui);
            });
        });
        let reveal = pick.navigate(ui, cx.focused, changes.len());
        dock.fill(|area| {
            lines::list(ui, "##setup-changes", area.size(), changes.len(), true, reveal, |n| {
                let (time, words) = &changes[n];
                copy |= lines::copy_row(ui, "setup-event", n, pick, time, words, t::TEXT, false);
            });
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
        layout::column(ui, |column| column.inset(Pad::all(PAD), |column| {
            column.gap(space::ICON);
            column.put(|_| Words::Title.show(ui, &cx.studio.fonts, words));
            column.put(|room| paragraph(ui, about, t::DIM, room.min(size::FORM_W + size::FORM_LABEL_W)));
        }));
    }

    pub(super) fn kinds(&mut self, cx: &mut Cx<'_, '_>) {
        self.title(cx, "Set up a device", "Choose what to play on. Setup checks the connection and guides you through each step.");
        let ui = cx.ui;
        let mut picked = None;
        layout::column(ui, |column| column.inset(Pad::sides(PAD, 0.0), |column| {
            let height = size::VALUE_ROW_INLINE + 2.0 * size::ROW + 2.0 * space::EDGE;
            column.put(|width| layout::tiles(ui, width, [size::SCREEN_STRIP[0], height], space::EDGE, Kind::ALL.len(), |n, tile| {
                let kind = Kind::ALL[n];
                if kind_card(cx, kind, tile) {
                    picked = Some(kind);
                }
            }));
        }));
        if let Some(kind) = picked {
            self.set_up(cx.app, kind);
        }
    }

    fn steps(&mut self, cx: &mut Cx<'_, '_>, now: &SetUp) {
        let ui = cx.ui;
        let kind = now.kind;
        let device = self.connection_device(&cx.app.devices).cloned();
        let done = device.as_ref().filter(|d| now.device.as_deref() == Some(d.id.as_str()));
        let title = match &device {
            Some(device) if done.is_some() => format!("{} is ready", device.name),
            Some(device) => format!("Set up {}", device.name),
            None => format!("Set up the {}", kind.words()),
        };
        let step = now.needs.iter().position(|(_, met)| !matches!(met, Met::Yes(_)));
        let progress = match step {
            Some(n) => format!("Step {} of {}", n + 1, now.needs.len()),
            None => "All checks passed".to_owned(),
        };
        let about = device.as_ref().filter(|d| !d.model.is_empty())
            .map_or_else(|| progress.clone(), |d| format!("{} · {progress}", d.model));
        let (words, does) = if done.is_some() {
            ("Done", "Shows the device")
        } else {
            ("Leave for later", "What is done stays done, and Add a device goes on from here")
        };
        let leave = Button::new("device-setup-leave", words, does);
        let mut played = false;
        let header_pad = Pad::sides(size::DIALOG_INSET, size::DIALOG_INSET - space::GROUP);
        layout::column(ui, |column| column.inset(header_pad, |column| {
            let leave_w = leave.natural(ui);
            let side = size::DEVICE_SETUP_PLATE;
            let columns = [Len::Is(side), Len::REST, Len::Is(leave_w)];
            let code = device.as_ref().map_or_else(|| example_code(kind), |d| d.code.as_str());
            let mut left = false;
            column.put(|width| layout::across(ui, [width, side], &columns, space::EDGE, |n, cell| match n {
                0 => Model::new(kind, code).plate(ui, &cx.studio.fonts, cell.corners().0, cell.size(), 1.0),
                1 => {
                    let title_h = { let _font = ui.push_font(cx.studio.fonts.title); ui.text_line_height() };
                    let height = title_h + space::GROUP + ui.text_line_height();
                    cell.stick(Stick::Left, [cell.width(), height]).draw(ui, |caption| {
                        layout::column_wide(ui, caption.width(), |column| {
                            column.gap(space::GROUP);
                            column.put(|room| {
                                let title = { let _font = ui.push_font(cx.studio.fonts.title); words::fit(ui, &title, room) };
                                Words::Title.show(ui, &cx.studio.fonts, &title);
                            });
                            column.put(|room| words::coloured(ui, t::DIM, words::fit(ui, &about, room)));
                        });
                    });
                }
                _ => {
                    left = cell.stick(Stick::Right, [leave_w, size::BUTTON]).draw(ui, |button| leave.width(button.width()).show(ui)).unwrap_or(false);
                }
            }));
            if left {
                self.adding = false;
                if let Some(device) = done {
                    self.pick(cx.app, &device.id);
                    self.ask(cx.app, "", &Ask::LeaveSetUp);
                }
            }
            if let Some(device) = done {
                let words = format!("Play on {}", device.name);
                let play = Button::new("device-setup-play", &words, "Builds the game, sends it there and starts it").icon(Icon::Play).tone(Tone::Primary).big();
                if column.put(|width| play.width(play.natural(ui).min(width)).off(cx.app.devices.play_off(device).as_deref()).show(ui)) {
                    self.pick(cx.app, &device.id);
                    self.ask(cx.app, "", &Ask::LeaveSetUp);
                    self.play(cx.app, device);
                    played = true;
                }
            }
        }));
        if played {
            return;
        }
        if let Some(trouble) = &now.trouble {
            crate::ui::kit::pane::inset(ui, ui.content_region_avail()[0], |width| {
                Banner { level: Level::Error, words: &trouble.what, amount: "", bar: None, about: &trouble.todo, note: "", acts: &[] }.show(ui, width);
            });
        }
        self.step_rows(cx, now, &|_| true);
    }

    /// The steps of `now` that `has` takes, one under the other.
    fn step_rows(&mut self, cx: &mut Cx<'_, '_>, now: &SetUp, has: &dyn Fn(Need) -> bool) {
        let rows: Vec<_> = now.needs.iter().filter(|(need, _)| has(*need)).collect();
        let next = rows.iter().position(|(_, met)| !matches!(met, Met::Yes(_)));
        start::rule(cx.ui, cx.ui.content_region_avail()[0]);
        for (n, (need, met)) in rows.into_iter().enumerate() {
            self.step(cx, now.kind, n, *need, met, next == Some(n));
        }
    }

    /// The set-up of the device that is on the page, under its name: the same
    /// steps, with no page of their own. Its last step is the button that
    /// plays, which comes back when these are done.
    pub(super) fn set_up_here(&mut self, cx: &mut Cx<'_, '_>, now: &SetUp) {
        let ui = cx.ui;
        let steps = |need: Need| need != Need::Link;
        let all = now.needs.iter().filter(|(need, _)| steps(*need)).count();
        let done = now.needs.iter().filter(|(need, met)| steps(*need) && matches!(met, Met::Yes(_))).count();
        let leave = Button::new("device-setup-leave", "Not now", "What is done stays done. The set-up goes on from here the next time");
        let mut left = false;
        crate::ui::kit::pane::inset(ui, ui.content_region_avail()[0], |width| {
            let leave_w = leave.natural(ui);
            layout::across(ui, [width, size::BUTTON], &[Len::REST, Len::Is(leave_w)], space::WORD, |n, cell| {
                if n == 0 {
                    cell.stick(Stick::Left, [cell.width(), ui.text_line_height()]).draw(ui, |area| {
                        let words = format!("Before the first game: {done} of {all} done");
                        words::coloured(ui, t::TEXT, words::fit(ui, &words, area.width()));
                    });
                } else {
                    left = leave.show(ui);
                }
            });
        });
        if let Some(trouble) = &now.trouble {
            crate::ui::kit::pane::inset(ui, ui.content_region_avail()[0], |width| {
                Banner { level: Level::Error, words: &trouble.what, amount: "", bar: None, about: &trouble.todo, note: "", acts: &[] }.show(ui, width);
            });
        }
        self.step_rows(cx, now, &steps);
        if left {
            self.ask(cx.app, "", &Ask::LeaveSetUp);
        }
    }

    /// One need: what it is and how it is met, and while it is the next what
    /// does it.
    fn step(&mut self, cx: &mut Cx<'_, '_>, kind: Kind, n: usize, need: Need, met: &Met, next: bool) {
        let ui = cx.ui;
        let width = ui.content_region_avail()[0];
        let (stage, about) = match met {
            Met::Yes(_) => (Stage::Done, ""),
            _ if next && need == Need::Signing && kind.apple() => (Stage::Next, match kind {
                Kind::Phone => "Choose the Apple team that signs the game for this phone.",
                Kind::Tablet => "Choose the Apple team that signs the game for this tablet.",
                _ => "Choose the Apple team that signs the game for this Apple TV.",
            }),
            _ if next => (Stage::Next, told::need_how(need, kind)),
            _ => (Stage::Later, ""),
        };
        let value = match met {
            Met::Yes(words) if matches!(need, Need::Connect | Need::Trust | Need::DeveloperMode) => words.clone(),
            Met::Yes(_) => check_value(need, met, next),
            _ => String::new(),
        };
        start::step_outcome(ui, n, stage, check_name(need, kind), "", &value, width);
        if next {
            let top = ui.cursor_screen_pos();
            let layers = crate::theme::Layers::split();
            let pad = Pad { left: STEP_WORDS, right: PAD, top: size::DIALOG_INSET - space::GROUP, bottom: size::DIALOG_INSET };
            layout::column_wide(ui, width, |column| column.inset(pad, |column| {
                column.put(|room| paragraph(ui, about, t::TEXT, room));
                if need == Need::Signing && kind.apple() {
                    let ready = column.put(|room| need_status(ui, room, kind, need, met));
                    column.space(size::DIALOG_INSET - space::GROUP);
                    let open = told::need_act(need, kind).filter(|_| ready)
                        .map(|(words, does)| Button::new("device-need-act", words, does));
                    if column.put(|_| self.details.sign(cx, kind, open)) {
                        self.need(cx, kind, need);
                    }
                } else {
                    column.gap(space::ICON);
                    column.put(|room| self.meet(cx, kind, need, met, room));
                }
            }));
            layers.fills();
            Area::new(top, [width, ui.cursor_screen_pos()[1] - top[1]]).paint(t::PANE);
        }
        start::rule(ui, width);
    }

    /// How the next need stands, and what does it.
    fn meet(&mut self, cx: &mut Cx<'_, '_>, kind: Kind, need: Need, met: &Met, room: f32) {
        let ui = cx.ui;
        if need == Need::PairCode {
            self.pairing(cx, met, room);
            return;
        }
        if !need_status(ui, room, kind, need, met) {
            return;
        }
        let act = told::need_act(need, kind);
        // A page about it does not do it: the person still says when it is done.
        let shows = matches!(need, Need::DeveloperMode | Need::Connect);
        let mut go = false;
        bar::action_group_spaced(ui, space::icon(), |row| {
            if need.typed() {
                let tip = Tip::new("Address", told::need_how(need, kind));
                let width = (room * 0.5).min(size::LEVEL_CARD);
                row.item(width, |ui| TextField::new("device-need-typed", tip, "192.168.1.20", width).show(ui, &mut self.setup.typed));
                go = returned(ui) && !self.setup.typed.trim().is_empty();
            }
            if let Some((words, does)) = act {
                let empty = need.typed() && self.setup.typed.trim().is_empty();
                let off = empty.then_some("Type its address");
                let tone = if shows { Tone::default() } else { Tone::Primary };
                go |= row.show(Button::new("device-need-act", words, does).tone(tone).off(off));
            }
            if go {
                self.need(cx, kind, need);
            }
            if (kind, need) == (Kind::AppleTv, Need::Connect) && row.show(in_xcode()) {
                self.ask(cx.app, "", &Ask::PairInXcode);
            }
            if *met == Met::Unseen && (act.is_none() || shows) && !need.typed() {
                let does = "ick can't see this one from here, so you say when it is done";
                if row.show(Button::new("device-need-said", "It is done", does).tone(Tone::Primary)) {
                    self.ask(cx.app, "", &Ask::Said { kind, need });
                }
            }
        });
    }

    /// An Apple TV is asked to pair first. The field for its code comes when
    /// it shows one.
    fn pairing(&mut self, cx: &mut Cx<'_, '_>, met: &Met, room: f32) {
        let ui = cx.ui;
        let stop = || Button::new("device-pair-stop", "Stop", "Ends the pairing. The Apple TV stays as it was");
        match met {
            Met::Doing(words) => {
                feedback::message(ui, Level::Info, words, room);
                feedback::progress(ui, room.min(size::FORM_W), None);
                if stop().show(ui) {
                    self.ask(cx.app, "", &Ask::StopPair);
                }
            }
            Met::Asks(words) => {
                feedback::explain(ui, Level::Info, words, room);
                let (mut go, mut stops) = (false, false);
                bar::action_group_spaced(ui, space::icon(), |row| {
                    let tip = Tip::new("Type the code on the TV", "It is sent to the Apple TV and kept nowhere");
                    let width = (room * 0.5).min(size::LEVEL_CARD);
                    row.item(width, |ui| TextField::new("device-need-typed", tip, "Type the code on the TV", width).show(ui, &mut self.setup.typed));
                    let empty = self.setup.typed.trim().is_empty();
                    go = returned(ui) && !empty;
                    let off = empty.then_some("Type the code the Apple TV shows");
                    go |= row.show(Button::new("device-need-act", "Pair", "Sends the code to the Apple TV").tone(Tone::Primary).off(off));
                    stops = row.show(stop());
                });
                if stops {
                    self.setup.forget();
                    self.ask(cx.app, "", &Ask::StopPair);
                } else if go {
                    match Code::typed(&std::mem::take(&mut self.setup.typed)) {
                        Ok(code) => {
                            self.ask(cx.app, "", &Ask::Code { code });
                        }
                        Err(why) => self.refused = Some((String::new(), why)),
                    }
                }
            }
            _ => self.pair_which(cx, room),
        }
    }

    /// The Apple TVs that can be paired: the one on the page or the only one,
    /// or each by its name.
    fn pair_which(&mut self, cx: &mut Cx<'_, '_>, room: f32) {
        let ui = cx.ui;
        let hub = &cx.app.devices;
        let shown = hub.shown().filter(|d| !self.adding && told::unpaired(d));
        let all: Vec<(String, String)> = match shown {
            Some(device) => vec![(device.id.clone(), device.name.clone())],
            None => hub.board.devices.iter().filter(|d| told::unpaired(d)).map(|d| (d.id.clone(), d.name.clone())).collect(),
        };
        let (words, does) = told::need_act(Need::PairCode, Kind::AppleTv).unwrap_or_default();
        let (mut picked, mut xcode) = (None, false);
        match all.as_slice() {
            [] => looks(ui, room, "ick looks for it, and goes on when it is there"),
            [(id, _)] => {
                bar::action_group_spaced(ui, space::icon(), |row| {
                    if row.show(Button::new("device-need-act", words, does).tone(Tone::Primary)) {
                        picked = Some(id);
                    }
                    xcode = row.show(in_xcode());
                });
            }
            several => {
                words::coloured(ui, t::DIM, words::fit(ui, "Several are not paired yet. Pick the one to set up.", room));
                for (id, name) in several {
                    let (key, words) = (format!("device-pair-{id}"), format!("Pair {name}…"));
                    let button = Button::new(&key, &words, does);
                    if button.width(button.natural(ui).min(room)).show(ui) {
                        picked = Some(id);
                    }
                }
            }
        }
        if let Some(id) = picked {
            self.pair(cx.app, id);
        } else if xcode || (all.len() != 1 && in_xcode().show(ui)) {
            self.ask(cx.app, "", &Ask::PairInXcode);
        }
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

/// Pairs an Apple TV in Xcode, for when it does not come up here.
fn in_xcode() -> Button<'static> {
    Button::new("device-pair-xcode", "Pair in Xcode…", "Opens Xcode's Device Hub. Press + there, then Pair Nearby Device… and the Apple TV")
}

/// Draw the current check's feedback and say whether it can take a command.
fn need_status(ui: &Ui, room: f32, kind: Kind, need: Need, met: &Met) -> bool {
    match met {
        Met::Doing(words) => {
            feedback::message(ui, Level::Info, words, room);
            feedback::progress(ui, room.min(size::FORM_W), None);
            return false;
        }
        Met::Never(why) => {
            feedback::explain(ui, Level::Error, why, room);
            return false;
        }
        Met::Looking => looks(ui, room, "Looking"),
        Met::No if need == Need::Connect || (!need.typed() && told::need_act(need, kind).is_none()) => {
            looks(ui, room, "ick looks for it, and goes on when it is done");
        }
        _ => {}
    }
    true
}

/// Something is waited for: a line of words over one that moves.
fn looks(ui: &Ui, room: f32, words: &str) {
    layout::column_wide(ui, room, |column| {
        column.gap(space::ICON);
        column.put(|width| words::coloured(ui, t::DIM, words::fit(ui, words, width)));
        column.put(|width| feedback::progress(ui, width.min(size::FORM_W * 0.5), None));
    });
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
