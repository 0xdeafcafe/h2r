//! The pane at the right: the game that runs on the device. Its picture,
//! pause, step and stop, how long its frames take and what memory it has,
//! and its log. With nothing running it says what comes here, and how the
//! last game there ended.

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
use crate::ui::kit::plot::{Plot, Point};
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, fill, text};
use crate::ui::shell::Cx;

/// How tall the chart of frame times and the plot of memory are, and the
/// least the log keeps under them: with less room they are a line of words.
const CHART: f32 = 48.0;
const PLOT: f32 = 64.0;
const LOG: f32 = 160.0;
/// The least the log's search is wide.
const SEARCH: f32 = 120.0;
/// A frame at 60 a second, and at 30.
const SIXTY: f32 = 1000.0 / 60.0;
const THIRTY: f32 = 1000.0 / 30.0;

#[derive(Default)]
pub(super) struct State {
    find: String,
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
    fn quiet(&mut self, cx: &mut Cx<'_, '_>, device: &Device) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let hub = &cx.app.devices;
        let on_its_way = hub.under_way(&device.id).is_some();
        let crash = hub.board.crashes(&device.id).first().map(|c| (c.what.clone(), c.at.map(told::ago)));
        let foot = if crash.is_some() { 3.0 * size::ROW + size::BUTTON + 3.0 * space::EDGE } else { 0.0 };
        let (words, hint) = if on_its_way {
            (format!("It is on its way to {}", device.name), "Its picture comes when the game answers")
        } else {
            (format!("Nothing runs on {}", device.name), "Its picture, log, frame times and memory show here while it does")
        };
        feedback::empty(ui, "device-watch-quiet", Icon::Play, &words, hint, None, [cx.room[0], cx.room[1] - foot]);
        let Some((what, when)) = crash else { return };
        end_at(ui, [x, y + cx.room[1] - foot]);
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
        // The picture has the shape it comes in, and at most half the pane.
        let [w, h] = live.shot.size.map(|v| v.max(1) as f32);
        let shape = if live.shot.size[0] == 0 { 9.0 / 16.0 } else { h / w };
        let tall = (width * shape).min(height * 0.5).round();
        self.picture(cx, live, [width, tall]);
        let left = top + height - ui.cursor_screen_pos()[1];
        if left >= CHART + PLOT + 2.0 * size::ROW + LOG {
            times(ui, live, width);
        } else {
            for words in [frames_words(live), memory_words(live)] {
                let [x, y] = ui.cursor_screen_pos();
                text(ui, &crate::theme::paint(), x + space::EDGE, y, size::ROW, width - 2.0 * space::EDGE, t::LABEL, &words);
                end_at(ui, [x, y + size::ROW]);
            }
        }
        let left = top + height - ui.cursor_screen_pos()[1];
        self.game_log(cx, live, [width, left]);
    }

    /// Pause, step, stop and the debugger.
    fn acts(&mut self, cx: &mut Cx<'_, '_>, device: &Device, live: &Live, width: f32) {
        let ui = cx.ui;
        let mut ask = None;
        let id = || device.id.clone();
        let debugger = Button::new("device-debugger", "Open in the debugger", "Stops the game at the next place the debugger holds it, with the code of the game beside it");
        let running = if live.paused { "Paused".to_owned() } else { format!("Running for {}", told::clock(live.for_s)) };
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
        cx.app.devices.looked = Some((live.device.clone(), Instant::now()));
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
        if take {
            let whole: Vec<String> = lines.iter().map(|n| told::log_line(&live.log[*n])).collect();
            copied(ui, &self.watch.pick.of(&whole).unwrap_or(&whole).join("\n"));
        }
        let room = [width, (y + height - foot).max(1.0)];
        if lines.is_empty() {
            let (words, hint) = if live.log.is_empty() { ("Nothing said yet", "What the game says comes here") } else { ("No line is like that", "Fewer words or a lower level show more") };
            feedback::empty(ui, "device-log-empty", Icon::Console, words, hint, None, room);
            return;
        }
        let pick = &mut self.watch.pick;
        let reveal = pick.navigate(ui, cx.focused, lines.len());
        lines::list(ui, "##device-game-log", room, lines.len(), true, reveal, |n| {
            let line = &live.log[lines[n]];
            lines::line(ui, "device-game-line", n, pick, &told::clock(line.at_s), &format!("{}: {}", line.from, line.words), ink(line.level), false);
        });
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
    let room = width - 2.0 * space::EDGE;
    text(ui, &dl, x + space::EDGE, y, size::ROW, room, t::LABEL, &frames_words(live));
    ui.set_cursor_screen_pos([x + space::EDGE, y + size::ROW]);
    let bars: Vec<Bar> = live.frame_ms.iter().enumerate().map(|(n, ms)| Bar { id: n as u64, value: *ms, marked: false, gap: false }).collect();
    let rules = [Rule { at: SIXTY, name: "60" }, Rule { at: THIRTY, name: "30" }];
    let does = "How long a frame took, a bar a second. A line is that many frames a second. The bars can't be picked";
    let top = live.frame_ms.iter().copied().fold(THIRTY * 1.2, f32::max).min(100.0);
    Chart { id: "device-frames", name: "Frame times", does, bars: &bars, rules: &rules, top, colour: t::ACCENT, picks: false }.show(ui, [room, CHART], None);
    let y = y + size::ROW + CHART + space::ICON;
    text(ui, &dl, x + space::EDGE, y, size::ROW, room, t::LABEL, &memory_words(live));
    ui.set_cursor_screen_pos([x + space::EDGE, y + size::ROW]);
    let points: Vec<Point> = live.memory_mb.iter().enumerate().map(|(n, mb)| Point { x: n as f32, y: *mb, within: None, marked: false }).collect();
    let most = live.memory_mb.iter().copied().fold(0.0, f32::max);
    let last = points.len().saturating_sub(1);
    let plot = Plot {
        id: "device-memory",
        name: "Memory",
        does: "What memory the game had, once a second",
        points: &points,
        others: &[],
        level: None,
        ends: Some([0.0, live.memory_most.unwrap_or(most * 1.2).max(1.0)]),
        value: &|mb| format!("{mb:.0} MB"),
        said: &|n| format!("{:.0} MB, {} s ago", points[n].y, last - n),
        feet: ["2 min ago", "This second"],
    };
    plot.show(ui, [room, PLOT], None);
    end_at(ui, [x, y + size::ROW + PLOT + space::ICON]);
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
