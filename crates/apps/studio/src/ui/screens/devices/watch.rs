//! The game's picture and transport in the document, its log below.

use std::sync::Arc;
use std::time::Instant;

use dear_imgui_rs::Ui;

use super::{Devices, copied, said};
use crate::app::device_hub::told;
use crate::app::map_pack::Picture;
use crate::devices::{Ask, Board, Device, Level, Live, View};
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::chart::{Bar, Chart, Rule};
use crate::ui::kit::feedback;
use crate::ui::kit::field;
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::lines::{self, Pick};
use crate::ui::kit::row::{self, facts};
use crate::ui::kit::start;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, fill, text};
use crate::ui::shell::Cx;

/// Height of the two histories below the picture.
const CHART: f32 = 48.0;
const PLOT: f32 = 64.0;
/// The least the log's search is wide.
const SEARCH: f32 = 120.0;
/// A frame at 60 a second, and at 30.
const SIXTY: f32 = 1000.0 / 60.0;
const THIRTY: f32 = 1000.0 / 30.0;

#[derive(Default)]
pub(super) struct State {
    find: String,
    pub(super) sample: Option<u64>,
    revealed: Option<u64>,
    /// The least serious lines that show.
    level: Level,
    pick: Pick,
    /// The picture as the window takes it, and which one it is.
    shot: Option<(String, u64, Arc<Picture>)>,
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
        let [w, h] = cx.room;
        let top = ui.cursor_screen_pos()[1];
        if let Some(live) = held(&mut cx.app.devices.board, &device.id) {
            self.acts(cx, device, &live, w);
            give_back(&mut cx.app.devices.board, live);
        } else {
            said(ui, Some(feedback::Level::Warning), "The game ended. These are its last readings.");
        }
        let Some(live) = readings(&cx.app.devices.board, &device.id) else { return };
        if live.samples.is_empty() {
            said(ui, None, "There are no timed readings from this game yet.");
            return;
        }
        let selected = &mut self.watch.sample;
        *selected = selected.filter(|id| live.samples.iter().any(|s| s.at_s as u64 == *id));
        let at = selected.and_then(|id| live.samples.iter().find(|s| s.at_s as u64 == id)).or_else(|| live.samples.last()).unwrap();
        let ms = at.frame_ms.map_or_else(|| "No frame reading".into(), |v| format!("{v:.1} ms average"));
        let mb = at.memory_mb.map_or_else(|| "No memory reading".into(), |v| format!("{v:.0} MB"));
        let height = ((top + h - ui.cursor_screen_pos()[1] - 2.0 * start::SECTION - size::BUTTON - size::ROW - 2.0 * space::EDGE) * 0.5).max(28.0);
        for memory in [false, true] {
            let (title, value) = if memory { ("Memory", &mb) } else { ("Frame time", &ms) };
            start::section_note(ui, title, value, w);
            if let Some(id) = history(ui, live, memory, [w, height], *selected, true) {
                *selected = Some(id);
            }
        }
        let first = told::clock(live.samples[0].at_s);
        let last = told::clock(live.samples.last().unwrap().at_s);
        let [x, y] = ui.cursor_screen_pos();
        for (i, label) in [first, told::clock(at.at_s), last].iter().enumerate() {
            let left = x + space::EDGE + (w - ui.calc_text_size(label)[0] - space::EDGE * 2.0) * i as f32 * 0.5;
            text(ui, &crate::theme::paint(), left, y, size::ROW, w, t::DIM, label);
        }
        end_at(ui, [x, y + size::ROW]);
        if Button::new("device-follow", "Follow latest", "Returns both charts and the log to the latest readings")
            .key(Bound::Own("Esc")).off(selected.is_none().then_some("Already following")).show(ui) {
            *selected = None;
        }
    }

    pub(super) fn last_picture(&mut self, cx: &mut Cx<'_, '_>) {
        let Some(device) = cx.app.devices.shown() else { return };
        let Some(live) = readings(&cx.app.devices.board, &device.id) else { return };
        let last = Live { device: live.device.clone(), shot: live.shot.clone(), view: live.view.clone(), ..Live::default() };
        let [w, h] = cx.room;
        self.picture(cx, &last, [w, (h - size::ROW).max(1.0)]);
    }

    pub(super) fn memory_panel(&mut self, cx: &mut Cx<'_, '_>) {
        let Some(device) = cx.app.devices.shown().cloned() else { return };
        let Some(live) = readings(&cx.app.devices.board, &device.id) else { return };
        let ui = cx.ui;
        let used = self.watch.sample.map_or_else(|| live.samples.last(), |id| live.samples.iter().find(|s| s.at_s as u64 == id)).and_then(|s| s.memory_mb);
        row::group(ui, &device.name);
        let amount = |v: Option<f32>| v.map_or_else(|| "Unknown".into(), |m| format!("{m:.0} MB"));
        let limit = live.memory_most.filter(|v| *v > 0.0);
        facts::kv(ui, "In use", &amount(used));
        facts::kv(ui, "Limit", &amount(limit));
        if let Some((used, max)) = used.zip(limit) {
            facts::kv(ui, "Room left", &amount(Some((max - used).max(0.0))));
            feedback::progress(ui, ui.content_region_avail()[0], Some((used / max).clamp(0.0, 1.0)));
        }
        row::group(ui, "What to try");
        if used.zip(limit).is_some_and(|(m, limit)| m >= 0.9 * limit) {
            said(ui, Some(feedback::Level::Warning), "Close to the memory limit. Try the same level with fewer packages and compare the readings.");
        } else {
            said(ui, None, "Compare the same section of the level twice. Check the log at a slow sample for loading or memory warnings.");
        }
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
        let at = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([at[0] + space::EDGE, at[1]]);
        if Button::new("device-see-crash", "See why", "Shows the times it ended by itself, and where in the game that was").show(ui) {
            cx.show_pane("crashes");
        }
    }

    fn live(&mut self, cx: &mut Cx<'_, '_>, device: &Device, live: &Live) {
        let ui = cx.ui;
        let [width, height] = cx.room;
        let top = ui.cursor_screen_pos()[1];
        self.acts(cx, device, live, width);
        let room = top + height - ui.cursor_screen_pos()[1] - size::ROW;
        let charts = width >= 440.0 && room > 180.0;
        let reserve = if charts { size::ROW + PLOT + space::ICON } else { size::ROW * 2.0 };
        self.picture(cx, live, [width, (room - reserve).max(1.0)]);
        if charts {
            times(ui, live, width);
        } else {
            for words in [frames_words(live), memory_words(live)] {
                let [x, y] = ui.cursor_screen_pos();
                text(ui, &crate::theme::paint(), x + space::EDGE, y, size::ROW, width - 2.0 * space::EDGE, t::LABEL, &words);
                end_at(ui, [x, y + size::ROW]);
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

    /// Pause, step, stop and the debugger.
    fn acts(&mut self, cx: &mut Cx<'_, '_>, device: &Device, live: &Live, width: f32) {
        let ui = cx.ui;
        let mut ask = None;
        let id = || device.id.clone();
        let debugger = Button::new("device-debugger", "Open in the debugger", "Stops the game at the next place the debugger holds it, with the code of the game beside it");
        let state = if live.paused { "Paused" } else { "Running" };
        let running = format!("{state} {} · {}", told::clock(live.for_s), live.plays);
        bar::pane_tools(ui, width, debugger.natural(ui) + space::ICON, |end| match end {
            End::Left => {
                let (icon, words, does) = if live.paused {
                    (Icon::Play, "Resume", "Lets the game go on")
                } else {
                    (Icon::Pause, "Pause", "Holds the game still, with its picture as it is")
                };
                let off = live.steps_off.as_deref();
                if Tool::new("device-pause", icon, words, does).key(Bound::Own("K")).on(live.paused).off(off).show(ui) {
                    ask = Some(pause(&device.id, live.paused));
                }
                bar::next(ui);
                let off = off.or((!live.paused).then_some("Pause it first"));
                if Tool::new("device-step", Icon::Forward, "Step", "Lets one tick of the game pass").key(Bound::Own(".")).off(off).show(ui) {
                    ask = Some(Ask::Step { device: id() });
                }
                bar::next(ui);
                if Tool::new("device-stop-live", Icon::Stop, "Stop", "Ends the game that runs there").key(Bound::Own("S")).show(ui) {
                    ask = Some(Ask::Stop { device: id() });
                }
                bar::gap(ui);
                bar::said(ui, &running);
            }
            End::Right => {
                bar::centred(ui, size::BUTTON, || {
                    if debugger.off(live.debugger_off.as_deref()).show(ui) {
                        ask = Some(Ask::Debugger { device: id() });
                    }
                });
            }
        });
        if let Some(ask) = ask {
            self.ask(cx.app, &device.id, &ask);
        }
        self.refused(ui, &device.id);
    }

    /// The game's picture, or why there is none.
    fn picture(&mut self, cx: &mut Cx<'_, '_>, live: &Live, room: [f32; 2]) {
        let ui = cx.ui;
        if cx.app.devices.board.live(&live.device).is_some() {
            cx.app.devices.looked = Some((live.device.clone(), Instant::now()));
        }
        let [x, y] = ui.cursor_screen_pos();
        let [w, h] = live.shot.size;
        let whole = w > 0 && h > 0 && live.shot.rgba.len() == (w as usize * h as usize * 4);
        let same = |(of, serial, _): &(String, u64, Arc<Picture>)| *of == live.device && *serial == live.shot.serial;
        if whole && !self.watch.shot.as_ref().is_some_and(same) {
            let picture = Picture { width: w, height: h, rgba: live.shot.rgba.to_vec() };
            self.watch.shot = Some((live.device.clone(), live.shot.serial, Arc::new(picture)));
        }
        let held = self.watch.shot.as_ref().filter(|(of, ..)| whole && *of == live.device);
        let shown = held.and_then(|(_, _, p)| cx.studio.map_list.picture(cx.gpu, "devices:game", p));
        fill(&crate::theme::paint(), [x, y], [x + room[0], y + room[1]], if shown.is_some() && !matches!(&live.view, View::None(_)) { crate::theme::STAGE } else { t::WELL });
        match (shown, &live.view) {
            (_, View::None(why)) => {
                feedback::empty(ui, "device-no-picture", Icon::Picture, "No picture comes from it", why, None, room);
            }
            (Some(picture), _) => {
                icon::fitted(ui, picture, [w as f32, h as f32], room);
                let words = told::view(&live.view);
                end_at(ui, [x, y + room[1]]);
                if !words.is_empty() {
                    text(ui, &crate::theme::paint(), x + space::EDGE, y + room[1], size::ROW, room[0] - 2.0 * space::EDGE, t::DIM, &words);
                    end_at(ui, [x, y + room[1] + size::ROW]);
                }
                return;
            }
            (None, _) => {
                feedback::empty(ui, "device-picture-waits", Icon::Picture, "Waiting for its picture", "It comes with the next frame the game sends", None, room);
            }
        }
        end_at(ui, [x, y + room[1]]);
    }

    /// The log of the game, with a search and the levels that show.
    fn game_log(&mut self, cx: &mut Cx<'_, '_>, live: &Live, [width, height]: [f32; 2]) {
        let ui = cx.ui;
        let levels = Level::ALL.map(|l| (told::level(l), "Shows the lines of the log that are at least this serious"));
        let beside = width - tabs::switch_width(ui, &levels) - size::TOOL - 4.0 * space::ICON;
        let [x, y] = ui.cursor_screen_pos();
        let one = beside >= SEARCH;
        let search_w = if one { beside } else { width - size::TOOL - 3.0 * space::ICON };
        ui.set_cursor_screen_pos([x + space::ICON, y + space::ICON]);
        field::search(ui, "device-log-find", Tip::new("Find in the log", "Shows the lines that have every word typed"), "Find in the log", &mut self.watch.find, search_w);
        let lines = told::found(&live.log, self.watch.level, &self.watch.find);
        let mut take = self.watch.pick.keys(ui, cx.focused);
        ui.set_cursor_screen_pos([x + 2.0 * space::ICON + search_w, y + space::ICON]);
        let copy = self.watch.pick.copy_words(lines.len(), "Copy the lines that show");
        let none = lines.is_empty().then_some("No line shows");
        take |= Tool::new("device-log-copy", Icon::Copy, &copy, "Copies them as text").off(none).show(ui);
        let mut foot = y + 2.0 * space::ICON + size::TOOL;
        ui.set_cursor_screen_pos(if one { [x + 3.0 * space::ICON + search_w + size::TOOL, y + space::ICON] } else { [x + space::ICON, foot] });
        let on = Level::ALL.iter().position(|l| *l == self.watch.level).unwrap_or(0);
        if let Some(to) = tabs::switch(ui, "device-log-level", &levels, on) {
            self.watch.level = Level::ALL[to];
            self.watch.pick.clear();
        }
        if !one {
            foot += size::TOOL + space::ICON;
        }
        end_at(ui, [x, foot]);
        let room = [width, (y + height - foot).max(1.0)];
        if lines.is_empty() {
            let (words, hint) = if live.log.is_empty() { ("Nothing said yet", "What the game says comes here") } else { ("No line is like that", "Fewer words or a lower level show more") };
            feedback::empty(ui, "device-log-empty", Icon::Console, words, hint, None, room);
            return;
        }
        let pick = &mut self.watch.pick;
        let second = self.watch.sample;
        let in_second = |n: usize| Some(live.log[lines[n]].at_s.floor() as u64) == second;
        let jump = second.is_some() && self.watch.revealed != second;
        let resume = second.is_none() && self.watch.revealed.is_some();
        self.watch.revealed = second;
        let reveal = pick.navigate(ui, cx.focused, lines.len()).or_else(|| resume.then_some(lines.len() - 1)).or_else(|| jump.then(|| (0..lines.len()).find(|&n| in_second(n))).flatten());
        lines::list(ui, "##device-game-log", room, lines.len(), second.is_none(), reveal, |n| {
            let line = &live.log[lines[n]];
            take |= lines::copy_row(ui, "device-game-line", n, pick, &told::clock(line.at_s), &format!("{}: {}", line.from, line.words), ink(line.level), in_second(n));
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
fn times(ui: &Ui, live: &Live, width: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let dl = crate::theme::paint();
    let room = width * 0.5 - 2.0 * space::EDGE;
    text(ui, &dl, x + space::EDGE, y, size::ROW, room, t::LABEL, &frames_words(live));
    ui.set_cursor_screen_pos([x + space::EDGE, y + size::ROW]);
    history(ui, live, false, [room, CHART], None, false);
    let left = x;
    let x = x + width * 0.5;
    text(ui, &dl, x + space::EDGE, y, size::ROW, room, t::LABEL, &memory_words(live));
    ui.set_cursor_screen_pos([x + space::EDGE, y + size::ROW]);
    history(ui, live, true, [room, PLOT], None, false);
    end_at(ui, [left, y + size::ROW + PLOT + space::ICON]);
}

fn readings<'a>(board: &'a Board, id: &str) -> Option<&'a Live> {
    board.live(id).or_else(|| board.ended.iter().find(|l| l.device == id))
}

fn history(ui: &Ui, live: &Live, memory: bool, size: [f32; 2], selected: Option<u64>, picks: bool) -> Option<u64> {
    let bars: Vec<Bar> = live.samples.iter().map(|s| {
        let v = if memory { s.memory_mb } else { s.frame_ms };
        Bar { id: s.at_s as u64, value: v.unwrap_or(f32::NAN), gap: v.is_none(), marked: !memory && v.is_some_and(|ms| ms > THIRTY) }
    }).collect();
    let high = if memory { live.memory_most.unwrap_or(1.0) } else { THIRTY * 1.3 };
    let top = bars.iter().fold(high, |a, b| a.max(b.value * 1.05));
    if memory {
        let chart = Chart { id: "device-memory", name: "Memory", does: "Memory used each second. Gaps mean no reading arrived.",
            bars: &bars, rules: &[], top, colour: t::OK, picks };
        chart.trend(ui, size, selected, "MB").picked
    } else {
        let rules = [Rule { at: SIXTY, name: "16.7 ms" }, Rule { at: THIRTY, name: "33.3 ms" }];
        let chart = Chart { id: "device-frames", name: "Frame time", does: "Average per sample. The guides show 60 and 30 frames a second. Gaps mean no reading arrived.",
            bars: &bars, rules: &rules, top, colour: t::ACCENT, picks };
        chart.show(ui, size, selected).picked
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
