//! The game's picture and transport in the document, its log below.

use std::sync::Arc;
use std::time::Instant;

use dear_imgui_rs::Ui;

use super::{Devices, copied, list::{edge_fact, edge_fact_status}, said};
use crate::app::device_hub::told;
use crate::app::map_pack::Picture;
use crate::devices::{Ask, Board, Device, Level, Live, View};
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::chart::{self, Bar, Chart, ChartHit, Rule};
use crate::ui::kit::feedback;
use crate::ui::kit::field;
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::lines::{self, Pick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::start;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::words;
use crate::ui::shell::Cx;

/// A frame at 60 a second, and at 30.
const SIXTY: f32 = 1000.0 / 60.0;
const THIRTY: f32 = 1000.0 / 30.0;
const FRAME_THRESHOLDS: [(&str, [f32; 4]); 2] = [("Over 16.7 ms", t::GOLD), ("Over 33.3 ms", t::ERROR)];

pub(super) struct State {
    find: String,
    pub(super) sample: Option<u64>,
    revealed: Option<u64>,
    /// The least serious lines that show.
    level: Level,
    pick: Pick,
    memory: bool,
    advice: bool,
    /// The picture as the window takes it, and which one it is.
    shot: Option<(String, u64, Arc<Picture>)>,
}

impl Default for State {
    fn default() -> Self {
        Self { find: String::new(), sample: None, revealed: None, level: Level::Debug, pick: Pick::default(), memory: true, advice: true, shot: None }
    }
}

/// Holds the game still, or lets it go on.
pub(super) fn pause(device: &str, paused: bool) -> Ask {
    let device = device.to_owned();
    if paused { Ask::Resume { device } } else { Ask::Pause { device } }
}

fn ink(level: Level) -> [f32; 4] {
    match level {
        Level::Debug => t::DIM,
        Level::Info => t::TEXT,
        Level::Warning => t::WARN,
        Level::Error => t::ERROR,
    }
}

/// How long a frame takes lately, and how many that is in a second.
fn frames(live: &Live) -> Option<(f32, f32)> {
    let last = &live.frame_ms[live.frame_ms.len().saturating_sub(10)..];
    let ms = last.iter().sum::<f32>() / last.len().max(1) as f32;
    (ms > 0.0).then(|| (ms, 1000.0 / ms))
}

fn frames_words(live: &Live) -> String {
    frames(live).map_or_else(|| "Frame times come with the next second".to_owned(), |(ms, a_second)| format!("{ms:.1} ms a frame, {a_second:.0} a second"))
}

fn memory_words(live: &Live) -> String {
    match (live.memory_mb.last(), live.memory_most) {
        (Some(mb), Some(most)) => format!("{mb:.0} of {most:.0} MB of memory"),
        (Some(mb), None) => format!("{mb:.0} MB of memory"),
        _ => "It does not say what memory it has".to_owned(),
    }
}

impl Devices {
    pub(super) fn has_readings(&self, app: &crate::app::App, d: &Device) -> bool {
        readings(&app.devices.board, &d.id).is_some()
    }

    pub(super) fn performance(&self, app: &crate::app::App, d: &Device) -> bool {
        !self.details.open && app.devices.performance.as_deref() == Some(&d.id)
            && self.has_readings(app, d) && app.devices.under_way(&d.id).is_none()
    }

    pub(super) fn change_view(&mut self, cx: &mut Cx<'_, '_>, d: &Device, performance: bool) {
        cx.app.devices.performance = performance.then(|| d.id.clone());
        self.details.open = false;
        self.watch.sample = None;
        self.watch.revealed = None;
        cx.show_pane(if performance { "memory" } else { "running" });
    }

    pub(super) fn performance_page(&mut self, cx: &mut Cx<'_, '_>, device: &Device) {
        let ui = cx.ui;
        self.refused(ui, &device.id);
        if cx.app.devices.board.live(&device.id).is_none() {
            said(ui, Some(feedback::Level::Warning), "The game ended. These are its last readings.");
        }
        let Some(live) = readings(&cx.app.devices.board, &device.id) else { return };
        if live.samples.is_empty() {
            said(ui, None, "There are no timed readings from this game yet.");
            return;
        }
        self.performance_readings(ui, live, Area::here(ui, ui.content_region_avail()));
    }

    fn performance_readings(&mut self, ui: &Ui, live: &Live, area: Area) {
        let selected = &mut self.watch.sample;
        *selected = selected.filter(|id| live.samples.iter().any(|s| s.at_s as u64 == *id));
        let at = selected.and_then(|id| live.samples.iter().find(|s| s.at_s as u64 == id)).or_else(|| live.samples.last()).unwrap();
        let ms = at.frame_ms.map_or_else(String::new, |v| format!("Last frame {v:.1} ms"));
        let mb = at.memory_mb.map_or_else(|| "No memory reading".into(), mb_words);
        let limit = live.memory_most.map_or_else(String::new, |limit| format!("{} limit", mb_words(limit)));
        let title = if limit.is_empty() { "Memory".to_owned() } else { format!("Memory  {limit}") };
        let frame = start::SECTION + size::LEVEL_CARD;
        let memory = start::SECTION + size::MEMORY_PLOT;
        let summary = if ms.is_empty() { 0.0 } else { size::PANE_TOOLS };
        let height = frame + memory + size::ROW + summary;
        let mut dock = Dock::new(ui, area.stick(Stick::Top, [area.width(), height]));
        let receipt = dock.cut(Edge::Bottom, Len::Is(summary));
        let time = dock.cut(Edge::Bottom, Len::Is(size::ROW));
        let plots = dock.rest();
        let parts = [Len::Rest { weight: frame, least: 0.0 }, Len::Rest { weight: memory, least: 0.0 }];
        let charts = [
            ("device-frame-history", "Frame time  Last 2 minutes", ""),
            ("device-memory-history", title.as_str(), mb.as_str()),
        ];
        for (n, (plot, (id, title, note))) in plots.rows(&parts, 0.0).into_iter().zip(charts).enumerate() {
            let hit = history_section(ui, plot, live, n == 1, title, note, *selected, true);
            if let Some(hit) = hit {
                *selected = hit.picked.or(*selected);
                if let Some(_menu) = menu::context(ui, id, &hit.at)
                    && MenuRow::from_label("Follow latest###device-follow").does("Returns both charts and the log to the latest readings")
                        .key(Bound::Own("Esc")).off(selected.is_none().then_some("Already following")).show(ui)
                {
                    *selected = None;
                }
            }
        }
        let first = live.samples[0].at_s;
        let last = live.samples.last().unwrap().at_s;
        let ticks = [first, first + (last - first) * 0.25, (first + last) * 0.5, first + (last - first) * 0.75, last];
        time.pad(Pad::sides(space::EDGE, 0.0)).draw(ui, |area| {
            let parts = [1.0, 2.0, 2.0, 2.0, 1.0].map(|weight| Len::Rest { weight, least: 0.0 });
            layout::across(ui, area.size(), &parts, 0.0, |n, cell| {
                let stick = [Stick::Left, Stick::Centre, Stick::Centre, Stick::Centre, Stick::Right][n];
                let seconds = if n == 2 && selected.is_some() { at.at_s } else { ticks[n] };
                let label = format!("{:0>5}", told::clock(seconds));
                let words = words::fit(ui, &label, cell.width());
                let measured = ui.calc_text_size(&words);
                cell.stick(stick, measured).draw(ui, |_| words::coloured(ui, t::DIM, words));
            });
        });
        receipt.draw(ui, |area| {
            let first = &live.samples[0];
            let rising = first.frame_ms.zip(at.frame_ms).is_some_and(|(first, now)| now > THIRTY && now > first)
                && first.memory_mb.zip(at.memory_mb).zip(live.memory_most)
                    .is_some_and(|((first, now), limit)| now > first && now >= 0.9 * limit);
            bar::pane_tools(ui, area.width(), ui.calc_text_size(&ms)[0].ceil(), |end| match end {
                End::Left if rising => bar::said(ui, "Frame time rose as memory filled."),
                End::Left => {}
                End::Right => bar::said(ui, &ms),
            });
        });
    }

    pub(super) fn last_picture(&mut self, cx: &mut Cx<'_, '_>) {
        let Some(device) = cx.app.devices.shown() else { return };
        let Some(live) = readings(&cx.app.devices.board, &device.id) else { return };
        let last = Live { device: live.device.clone(), shot: live.shot.clone(), view: live.view.clone(), paused: live.paused, ..Live::default() };
        let area = Area::here(cx.ui, cx.room);
        self.picture(cx, &last, area, None);
    }

    pub(super) fn memory_panel(&mut self, cx: &mut Cx<'_, '_>) {
        let Some(device) = cx.app.devices.shown().cloned() else { return };
        let Some(live) = readings(&cx.app.devices.board, &device.id) else { return };
        let ui = cx.ui;
        let used = self.watch.sample.map_or_else(|| live.samples.last(), |id| live.samples.iter().find(|s| s.at_s as u64 == id)).and_then(|s| s.memory_mb);
        let mut state = self.watch.memory;
        let mut advice = self.watch.advice;
        let amount = |v: Option<f32>| v.map_or_else(|| "Unknown".into(), mb_words);
        let limit = live.memory_most.filter(|v| *v > 0.0);
        form::band(ui, "device-memory-state", &device.name, "", &mut state);
        if state {
            let near = used.zip(limit).is_some_and(|(used, limit)| used >= 0.9 * limit);
            edge_fact_status(ui, "In use", &amount(used), false, if near { t::GOLD } else { t::TEXT });
            edge_fact(ui, "Limit", &amount(limit));
            if let Some((used, max)) = used.zip(limit) {
                edge_fact(ui, "Room left", &amount(Some((max - used).max(0.0))));
                crate::ui::kit::pane::inset(ui, ui.content_region_avail()[0], |width| {
                    let portion = (used / max).clamp(0.0, 1.0);
                    let ink = if portion >= 0.9 { t::GOLD } else { t::OK };
                    feedback::progress_labelled(ui, [width, size::DEVICE_MEMORY_METER], Some(portion), ink, "");
                });
            }
        }
        form::band(ui, "device-memory-advice", "What to try", "", &mut advice);
        if advice {
            if used.zip(limit).is_some_and(|(m, limit)| m >= 0.9 * limit) {
                said(ui, Some(feedback::Level::Warning), "Close to the memory limit");
                said(ui, None, "Stop the game and try the same level with fewer packages.");
            } else {
                said(ui, None, "Compare the same section of the level twice. Check the log at a slow sample for loading or memory warnings.");
            }
            let running = cx.app.devices.board.live(&device.id).is_some();
            crate::ui::kit::pane::inset(ui, ui.content_region_avail()[0], |_| {
                bar::action_group(ui, |row| {
                    if row.show(Button::new("device-memory-stop", "Stop game", "Ends the game that runs there")
                        .icon(Icon::Stop).key(Bound::Own("S")).off((!running).then_some("The game has ended")))
                    {
                        self.stop(cx.app, &device);
                    }
                    if row.show(Button::new("device-memory-details", "Details…", "Shows build and install options").key(Bound::Own("D"))) {
                        self.details.toggle();
                    }
                });
            });
        }
        self.watch.memory = state;
        self.watch.advice = advice;
        self.previous_exits(cx, &device);
    }

    pub(super) fn watch_pane(&mut self, cx: &mut Cx<'_, '_>) {
        let Some(device) = cx.app.devices.shown().cloned() else {
            feedback::empty(cx.ui, "device-watch-none", Icon::Play, "No device yet", "The game on it shows here: picture, log and times", None, cx.room);
            return;
        };
        let Some(live) = held(&mut cx.app.devices.board, &device.id) else { return self.quiet(cx, &device) };
        self.live(cx, &device, &live);
        give_back(&mut cx.app.devices.board, live);
    }

    /// Nothing runs there: what will be here, and how the last game ended.
    pub(super) fn quiet(&mut self, cx: &mut Cx<'_, '_>, device: &Device) {
        let ui = cx.ui;
        let hub = &cx.app.devices;
        let Some((what, when)) = hub.board.crashes(&device.id).first().map(|c| (c.what.clone(), c.at.map(told::ago))) else { return };
        let when = when.map(|w| format!(", {w}")).unwrap_or_default();
        said(ui, Some(feedback::Level::Warning), &format!("The last game there ended by itself{when}. {}.", what.trim_end_matches('.')));
        let picked = layout::column(ui, |column| column.inset(Pad::sides(space::EDGE, 0.0), |column| column.put(|width| {
            let button = Button::new("device-see-crash", "See why", "Shows the times it ended by itself, and where in the game that was");
            button.width(button.natural(ui).min(width)).show(ui)
        })));
        if picked {
            cx.show_pane("crashes");
        }
    }

    fn live(&mut self, cx: &mut Cx<'_, '_>, device: &Device, live: &Live) {
        let ui = cx.ui;
        self.refused(ui, &device.id);
        let area = Area::here(ui, ui.content_region_avail());
        let mut dock = Dock::new(ui, area);
        let charts = area.width() >= size::FORM_W && area.height() > size::LEVEL_CARD + size::ROW;
        let reserve = if charts { start::SECTION + size::DEVICE_CHART } else { size::ROW * 2.0 };
        let footer = dock.cut(Edge::Bottom, Len::Is(reserve));
        self.picture(cx, live, dock.rest(), Some(&device.name));
        if charts {
            times(ui, live, footer);
        } else {
            let captions = [frames_words(live), memory_words(live)];
            let footer = footer.pad(Pad::sides(space::EDGE, 0.0));
            for (row, label) in footer.rows(&[Len::REST; 2], 0.0).into_iter().zip(captions) {
                row.stick(Stick::Left, [row.width(), ui.text_line_height()]).draw(ui, |row| {
                    words::coloured(ui, t::LABEL, words::fit(ui, &label, row.width()));
                });
            }
        }
    }

    pub(super) fn log_of_game(&mut self, cx: &mut Cx<'_, '_>) {
        let Some(id) = cx.app.devices.shown().map(|d| d.id.clone()) else { return };
        if let Some(live) = held(&mut cx.app.devices.board, &id) {
            self.game_log(cx, &live, cx.room);
            give_back(&mut cx.app.devices.board, live);
        } else if let Some(at) = cx.app.devices.board.ended.iter().position(|l| l.device == id) {
            let previous = cx.app.devices.board.ended.remove(at);
            self.game_log(cx, &previous, cx.room);
            cx.app.devices.board.ended.insert(at, previous);
        }
    }

    /// The view, transport and debugger share the document tool bar.
    pub(super) fn watch_tools(&mut self, cx: &mut Cx<'_, '_>, device: &Device) {
        let ui = cx.ui;
        let Some(live) = readings(&cx.app.devices.board, &device.id) else { return };
        let playing = cx.app.devices.board.live(&device.id).is_some();
        let ended = (!playing).then_some("The game has ended");
        let paused = live.paused;
        let steps_off = live.steps_off.clone();
        let debugger_off = live.debugger_off.clone();
        let running = if paused {
            format!("Paused at {}", told::clock(live.for_s))
        } else {
            format!("Running for {}", told::clock(live.for_s))
        };
        let running = match (&live.follows, &live.stopped) {
            (Some(follows), _) => format!("{running}. {}", follows.words()),
            (None, Some(why)) => format!("{running}. {}", why.what),
            (None, None) => running,
        };
        let active_view = usize::from(self.performance(cx.app, device));
        let views = [("Game", "Shows the game picture (V)"), ("Performance", "Compares frame times with memory use (V)")];
        let mut view = None;
        let mut ask = None;
        let id = || device.id.clone();
        let debugger = Button::new("device-debugger", "Open in debugger", "Stops the game at the next place the debugger holds it, with the code of the game beside it");
        bar::tools(ui, "device-watch-tools", cx.room[0], debugger.natural(ui), |end, _| match end {
            End::Left => {
                view = tabs::switch(ui, "device-view", &views, active_view).or(view);
                bar::gap(ui);
                if !playing {
                    bar::said(ui, "Game ended");
                    self.command_stop(cx);
                    return;
                }
                let (icon, words, does) = if paused {
                    (Icon::Play, "Resume", "Lets the game go on")
                } else {
                    (Icon::Pause, "Pause", "Holds the game still, with its picture as it is")
                };
                let off = ended.or(steps_off.as_deref());
                if Tool::new("device-pause", icon, words, does).key(Bound::Own("K")).on(paused).off(off).show(ui) {
                    ask = Some(pause(&device.id, paused));
                }
                bar::next(ui);
                let off = off.or((!paused).then_some("Pause it first"));
                if Tool::new("device-step", Icon::Forward, "Step", "Lets one tick of the game pass").key(Bound::Own(".")).off(off).show(ui) {
                    ask = Some(Ask::Step { device: id() });
                }
                bar::next(ui);
                if Tool::new("device-stop-live", Icon::Stop, "Stop", "Ends the game that runs there").key(Bound::Own("S")).off(ended).show(ui) {
                    ask = Some(Ask::Stop { device: id() });
                }
                bar::gap(ui);
                bar::said(ui, &running);
                self.command_stop(cx);
            }
            End::Right if playing => {
                bar::centred(ui, size::BUTTON, || {
                    if debugger.off(ended.or(debugger_off.as_deref())).show(ui) {
                        ask = Some(Ask::Debugger { device: id() });
                    }
                });
            }
            End::Right => {}
        });
        if let Some(view) = view {
            self.change_view(cx, device, view == 1);
        }
        if let Some(ask) = ask {
            self.ask(cx.app, &device.id, &ask);
        }
    }

    /// The game's picture, or why there is none.
    fn picture(&mut self, cx: &mut Cx<'_, '_>, live: &Live, area: Area, name: Option<&str>) {
        let ui = cx.ui;
        if cx.app.devices.board.live(&live.device).is_some() {
            cx.app.devices.looked = Some((live.device.clone(), Instant::now()));
        }
        let [w, h] = live.shot.size;
        let whole = w > 0 && h > 0 && live.shot.rgba.len() == (w as usize * h as usize * 4);
        let same = |(of, serial, _): &(String, u64, Arc<Picture>)| *of == live.device && *serial == live.shot.serial;
        if whole && !self.watch.shot.as_ref().is_some_and(same) {
            let picture = Picture { width: w, height: h, rgba: live.shot.rgba.to_vec() };
            self.watch.shot = Some((live.device.clone(), live.shot.serial, Arc::new(picture)));
        }
        let held = self.watch.shot.as_ref().filter(|(of, ..)| whole && *of == live.device);
        let shown = held.and_then(|(_, _, p)| cx.studio.map_list.picture(cx.gpu, "devices:game", p));
        let has_picture = shown.is_some() && !matches!(&live.view, View::None(_));
        area.paint(if has_picture { crate::theme::STAGE } else { t::WELL }).draw(ui, |area| match (shown, &live.view) {
            (_, View::None(why)) => {
                feedback::empty(ui, "device-no-picture", Icon::Picture, "No picture comes from it", why, None, area.size());
            }
            (Some(picture), _) => {
                let (min, max) = area.corners();
                crate::ui::kit::card::cover(ui, (picture, [w, h]), min, max, [0.5; 2]);
                let paint = crate::theme::paint();
                let _clip = paint.clip(min, max);
                let labels = area.pad(Pad::all(space::EDGE));
                if let Some(name) = name {
                    picture_chip(ui, labels, Stick::TopLeft, name, &live.plays);
                }
                if live.paused && name.is_none() {
                    picture_chip(ui, labels, Stick::BottomLeft, "Paused", "");
                } else {
                    let words = match &live.view {
                        View::Live { per_s, .. } => format!("{per_s:.0} pictures/s"),
                        view => told::view(view),
                    };
                    if !words.is_empty() {
                        picture_chip(ui, labels, Stick::BottomRight, &words, "");
                    }
                }
            }
            (None, _) => {
                feedback::empty(ui, "device-picture-waits", Icon::Picture, "Waiting for its picture", "It comes with the next frame the game sends", None, area.size());
            }
        });
    }

    /// The log of the game, with a search and the levels that show.
    fn game_log(&mut self, cx: &mut Cx<'_, '_>, live: &Live, room: [f32; 2]) {
        let ui = cx.ui;
        let mut dock = Dock::new(ui, Area::here(ui, room));
        let levels = ["All", "Info", "Warnings", "Errors"].map(|words| (words, "Shows the lines of the log that are at least this serious"));
        let on = Level::ALL.iter().position(|l| *l == self.watch.level).unwrap_or(0);
        let mut take = self.watch.pick.keys(ui, cx.focused);
        let mut lines = None;
        dock.top(size::PANE_TOOLS, |bar| {
            let tools = size::LOG_ACTIONS.min((bar.width() - tabs::switch_width(ui, &levels) - space::edge()).max(size::TOOL));
            let search_w = (tools - size::TOOL).max(1.0);
            bar::pane_bar(ui, "device-log-tools", bar.width(), tools, |end, _| match end {
                End::Left => {
                    if let Some(to) = tabs::switch(ui, "device-log-level", &levels, on) {
                        self.watch.level = Level::ALL[to];
                        self.watch.pick.clear();
                    }
                }
                End::Right => {
                    if tools > size::TOOL {
                        field::search(ui, "device-log-find", Tip::new("Find in log", "Shows the lines that have every word typed"), "Find in log", &mut self.watch.find, search_w);
                        bar::next(ui);
                    }
                    let found = told::found(&live.log, self.watch.level, &self.watch.find);
                    let copy = self.watch.pick.copy_words(found.len(), "Copy the lines that show");
                    take |= Tool::new("device-log-copy", Icon::Copy, &copy, "Copies them as text").off(found.is_empty().then_some("No line shows")).show(ui);
                    lines = Some(found);
                }
            });
        });
        let lines = lines.unwrap_or_else(|| told::found(&live.log, self.watch.level, &self.watch.find));
        if lines.is_empty() {
            let (words, hint) = if live.log.is_empty() { ("Nothing said yet", "What the game says comes here") } else { ("No line is like that", "Fewer words or a lower level show more") };
            dock.fill(|area| feedback::empty(ui, "device-log-empty", Icon::Console, words, hint, None, area.size()));
            return;
        }
        let pick = &mut self.watch.pick;
        let second = self.watch.sample;
        let in_second = |n: usize| Some(live.log[lines[n]].at_s.floor() as u64) == second;
        let jump = second.is_some() && self.watch.revealed != second;
        let resume = second.is_none() && self.watch.revealed.is_some();
        self.watch.revealed = second;
        let reveal = pick.navigate(ui, cx.focused, lines.len()).or_else(|| resume.then_some(lines.len() - 1)).or_else(|| jump.then(|| (0..lines.len()).find(|&n| in_second(n))).flatten());
        dock.fill(|area| {
            lines::list(ui, "##device-game-log", area.size(), lines.len(), second.is_none(), reveal, |n| {
                let line = &live.log[lines[n]];
                take |= lines::copy_row(ui, "device-game-line", n, pick, &told::clock(line.at_s), &format!("{}: {}", line.from, line.words), ink(line.level), in_second(n));
            });
        });
        if take {
            let whole: Vec<String> = lines.iter().map(|n| told::log_line(&live.log[*n])).collect();
            copied(ui, &pick.of(&whole).unwrap_or(&whole).join("\n"));
        }
    }
}

/// The game on `id` to draw from, while the app can still be asked for
/// things. Its log is thousands of lines, so it is moved out of the board
/// and not copied; [`give_back`] ends that in the same frame.
fn held(board: &mut Board, id: &str) -> Option<Live> {
    let live = board.live.iter_mut().find(|l| l.device == id)?;
    let log = std::mem::take(&mut live.log);
    Some(Live { log, ..live.clone() })
}

fn give_back(board: &mut Board, mut drawn: Live) {
    // One that was stopped meanwhile takes its log with it.
    if let Some(live) = board.live.iter_mut().find(|l| l.device == drawn.device) {
        drawn.log.append(&mut live.log);
        live.log = drawn.log;
    }
}

/// The frame times and the memory of the last two minutes.
fn times(ui: &Ui, live: &Live, area: Area) {
    let frame = frames(live).map_or_else(String::new, |(ms, _)| format!("{ms:.1} ms"));
    let memory = match (live.memory_mb.last(), live.memory_most) {
        (Some(mb), Some(most)) => format!("{} of {}", words::thousands(mb.round() as usize), mb_words(most)),
        (Some(mb), None) => mb_words(*mb),
        _ => String::new(),
    };
    let charts = [("Frame time  2 min", frame), ("Memory  2 min", memory)];
    for (n, (plot, (title, note))) in area.columns(&[Len::REST; 2], space::ICON).into_iter().zip(charts).enumerate() {
        history_section(ui, plot, live, n == 1, title, &note, None, false);
    }
}

fn mb_words(value: f32) -> String {
    format!("{} MB", words::thousands(value.round() as usize))
}

#[allow(clippy::too_many_arguments)]
fn history_section(ui: &Ui, area: Area, live: &Live, memory: bool, title: &str, note: &str, selected: Option<u64>, picks: bool) -> Option<ChartHit> {
    let mut dock = Dock::new(ui, area);
    dock.top(start::SECTION, |head| {
        if picks && !memory {
            let width = chart::legend_width(ui, &FRAME_THRESHOLDS).min(head.width() * 0.5);
            start::section(ui, title, head.width(), [width, size::ROW], || {
                chart::legend(ui, width, size::ROW, &FRAME_THRESHOLDS);
            });
        } else {
            start::section_note(ui, title, note, head.width());
        }
    });
    dock.fill(|plot| history(ui, live, memory, plot.size(), selected, picks))
}

fn picture_chip(ui: &Ui, area: Area, stick: Stick, name: &str, facts: &str) {
    let detail = if facts.is_empty() { 0.0 } else { ui.calc_text_size(facts)[0].ceil() + space::WORD };
    let width = ui.calc_text_size(name)[0].ceil() + detail + 2.0 * space::WORD;
    let chip = area.stick(stick, [width, size::CHIP]);
    if chip.height() >= size::CHIP && chip.width() > 2.0 * space::WORD {
        let (min, max) = chip.corners();
        bar::facts(ui, [min[0], max[1]], chip.width(), name, facts);
    }
}

fn readings<'a>(board: &'a Board, id: &str) -> Option<&'a Live> {
    board.live(id).or_else(|| board.ended.iter().find(|l| l.device == id))
}

fn history(ui: &Ui, live: &Live, memory: bool, size: [f32; 2], selected: Option<u64>, picks: bool) -> ChartHit {
    let bars: Vec<Bar> = live.samples.iter().map(|s| {
        let v = if memory { s.memory_mb } else { s.frame_ms };
        Bar { id: s.at_s as u64, value: v.unwrap_or(f32::NAN), gap: v.is_none(), marked: !memory && v.is_some_and(|ms| ms > THIRTY) }
    }).collect();
    let high = if memory { live.memory_most.unwrap_or(1.0) } else { THIRTY * 1.3 };
    let top = bars.iter().fold(high, |a, b| a.max(b.value * 1.05));
    if memory {
        let rules: Vec<_> = live.memory_most.map(|at| Rule { at, name: "" }).into_iter().collect();
        let top = top.max(live.memory_most.map_or(0.0, |v| v * 1.01));
        let chart = Chart { id: "device-memory", name: "Memory", does: "Memory used each second. Gaps mean no reading arrived.",
            bars: &bars, rules: &rules, top, colour: t::OK, picks };
        chart.trend(ui, size, selected, "MB")
    } else {
        let rules = [Rule { at: SIXTY, name: "" }, Rule { at: THIRTY, name: "" }];
        let chart = Chart { id: "device-frames", name: "Frame time", does: "Average per sample. The guides show 60 and 30 frames a second. Gaps mean no reading arrived.",
            bars: &bars, rules: &rules, top, colour: t::INFO, picks };
        chart.show(ui, size, selected)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::device_hub::stand_in;

    #[test]
    fn the_log_is_lent_to_the_page_and_whole_again_after() {
        let mut board = Board { live: vec![stand_in::live("tv", stand_in::LIVE)], ..Board::default() };
        let before = board.clone();
        let drawn = held(&mut board, "tv").unwrap();
        assert_eq!(drawn, before.live[0]);
        assert!(board.live[0].log.is_empty(), "moved, not copied");
        give_back(&mut board, drawn);
        assert_eq!(board, before);

        let drawn = held(&mut board, "tv").unwrap();
        board.live.clear();
        give_back(&mut board, drawn);
        assert!(board.live.is_empty(), "a game that was stopped stays gone");
        assert!(held(&mut board, "tv").is_none());
    }

    #[test]
    fn frames_are_said_in_both_ways() {
        let mut live = stand_in::live("tv", stand_in::LIVE);
        live.frame_ms = vec![20.0; 12];
        assert_eq!(frames_words(&live), "20.0 ms a frame, 50 a second");
        assert_eq!(memory_words(&Live { memory_mb: vec![1200.0], ..Live::default() }), "1200 MB of memory");
        live.frame_ms.clear();
        assert!(frames(&live).is_none());
    }
}
