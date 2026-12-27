//! The World's status screen, drawn over the World in place of the game's
//! picture (`play::recovery`; docs/apps/studio/game-view.md, "The World's
//! status screen"): one card, centred in the World, that says it all once.
//!
//! ```text
//! ╭──────────────────────────────────────────────╮
//! │ Title                     (the phase's words) │
//! │ The reason, one line, cut at 200 characters   │
//! │ the state's own line (exit code, restarts)    │
//! │ [Primary action] [Stop] [More ▾]              │
//! │ phase · map · attempt · host                  │
//! │ ▸ Technical details                           │
//! ╰──────────────────────────────────────────────╯
//! ```
//!
//! One primary action for the phase, **Stop** while something runs and a
//! **More** menu with the other way out, **Copy details**, **Open log** and
//! **Open crash report**, and each file's path to copy. An open that fails
//! says why beside the actions, with **Copy file path**. The whole reason,
//! the first failure, the log's tail and the crash report's frames fold
//! under **Technical details**. A start that found no `h2`, or an `h2`
//! older than Studio (`play::h2_settings`), says so in one sentence and
//! offers **Locate h2…**. The card sits in a pane of the World's own
//! rectangle that scrolls, so nothing falls outside it at any size. Only
//! the level's own picture ever shows after it: nothing of an earlier map
//! is held behind it.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};

use dear_imgui_rs::{ChildFlags, StyleColor, StyleVar, Ui, WindowFlags};

use crate::play::recovery::{self as rec, Crashed, Phase, Recovery, Starting, Step};
use crate::play::run::Record;
use crate::play::{exit, h2_settings};
use crate::theme::{self, icon};
use crate::ui::controls::{self, MenuItem, MenuRow, action_group};
use crate::ui::kit::tips::{self, Bound};

/// How many of the log's last lines the screen shows.
const TAIL_SHOWN: usize = 10;
/// How many of the crash report's frames the screen shows.
const FRAMES_SHOWN: usize = 8;
/// Below this height the screen is compact: the reason on one line before
/// the actions, and a start shows only its step under way.
const COMPACT_H: f32 = 260.0;

/// What the screen asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Act {
    /// Start the open level's game again (after an exit, a stop or a
    /// failed start with no game left).
    Retry,
    /// Open the link to the running game again.
    Reconnect,
    /// End Studio's own game, alive on its menu or behind a dead link, and
    /// start the open level again (`Play::reload_world`).
    Reload,
    /// End the game and stay stopped.
    Stop,
    /// Pick the `h2` binary (the Game panel's h2 path) and start again: a
    /// start that found none cannot find one by retrying.
    LocateH2,
}

impl Act {
    /// What it does, a button's tooltip.
    pub(super) fn does(self) -> &'static str {
        match self {
            Self::Retry => "Starts the game again on the level that is open here",
            Self::Reconnect => "Tries the running game's link at once, without waiting for the next try",
            Self::Reload => "Ends the game, then starts it again on the open level",
            Self::Stop => "Stops the game. One that is lost or not up yet stays off until you start it",
            Self::LocateH2 => "Picks the h2 program on this Mac that runs the game",
        }
    }
}

/// What the screen reads.
pub(super) struct Screen<'a> {
    pub recovery: &'a Recovery,
    pub phase: Phase,
    pub run: &'a Record,
    /// The open map.
    pub map: Option<&'a str>,
    /// Why Retry cannot run now (another game is running or connected).
    pub retry_off: Option<&'a str>,
    /// Why Reload cannot run now (the session may not replace the map).
    pub reload_off: Option<&'a str>,
    /// Studio's own game process runs (Reload and Stop have one to end).
    pub own_game: bool,
    /// The game has left a request unanswered: for how long, the title
    /// already saying why (`play::recovery::Busy::short`).
    pub busy: Option<&'a str>,
}

/// One action as the screen offers it: what it does, its words and its id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Offer {
    pub act: Act,
    pub label: &'static str,
    pub id: &'static str,
}

const fn offer(act: Act, label: &'static str, id: &'static str) -> Offer {
    Offer { act, label, id }
}

/// The one primary action of `r` in `phase`: **Reconnect now** for a
/// dropped link, **Reload level** for a level that fell back to the menu,
/// **Restart game** after an exit, **Start live view** after a stop. A
/// start under way has none (Stop is beside it).
pub(super) fn primary(r: &Recovery, phase: Phase) -> Option<Offer> {
    // No h2 to start, or one older than Studio: picking one is the way
    // on, not a retry.
    if (names_no_h2(r) || names_older_h2(r)) && phase_off(phase, Act::Retry).is_none() {
        return Some(offer(Act::LocateH2, "Locate h2\u{2026}", "world-locate-h2"));
    }
    match (r, phase) {
        // A retry that started nothing after `rec::SLOW` (`Phase::Stalled`)
        // may be asked again.
        (Recovery::Retrying { slow: true, .. }, _) | (_, Phase::Stalled) => Some(offer(Act::Retry, "Try again", "render-retry")),
        (_, Phase::Reconnecting | Phase::Lost) => Some(offer(Act::Reconnect, "Reconnect now", "world-reconnect")),
        (_, Phase::LoadFailed) => Some(offer(Act::Reload, "Reload level", "world-reload")),
        (_, Phase::Exited) => Some(offer(Act::Retry, "Restart game", "render-retry")),
        (_, Phase::RetryDue) => Some(offer(Act::Retry, "Restart now", "render-retry")),
        (_, Phase::Stopped | Phase::Idle) => Some(offer(Act::Retry, "Start live view", "render-retry")),
        (_, Phase::Starting | Phase::WaitingForMap | Phase::Live) => None,
    }
}

/// The reason is that no `h2` binary was found (`launch::NO_H2`).
pub(super) fn names_no_h2(r: &Recovery) -> bool {
    r.reason().is_some_and(|why| why.contains(crate::play::launch::NO_H2_MARK))
}

/// The reason is an `h2` older than Studio (`h2_settings::OLDER_MARK`):
/// a retry runs the same `h2` again.
pub(super) fn names_older_h2(r: &Recovery) -> bool {
    r.reason().is_some_and(|why| why.contains(h2_settings::OLDER_MARK))
}

/// The other way out in **More**: on a dropped link with Studio's own
/// game, end it and start the level again instead of waiting on the link.
pub(super) fn alternatives(phase: Phase, own_game: bool) -> Vec<Offer> {
    match phase {
        Phase::Reconnecting | Phase::Lost if own_game => vec![offer(Act::Reload, "Restart game", "world-reload")],
        _ => Vec::new(),
    }
}

/// Why `act` is not offered in `phase`.
pub(super) fn phase_off(phase: Phase, act: Act) -> Option<&'static str> {
    match (act, phase) {
        // A stalled retry runs nothing: asking again is no second game.
        (Act::Retry, Phase::Exited | Phase::RetryDue | Phase::Stopped | Phase::Idle | Phase::Stalled) => None,
        (Act::Retry, Phase::Reconnecting | Phase::Lost) => Some("The game is still running: reconnect to it"),
        (Act::Retry, Phase::LoadFailed) => Some("The game is still running: reload the level"),
        (Act::Retry, Phase::Starting | Phase::WaitingForMap) => Some("The game is starting"),
        (Act::Retry, Phase::Live) => Some("The game is live"),
        (Act::Reconnect, Phase::Reconnecting | Phase::Lost) => None,
        (Act::Reconnect, _) => Some("There is no link to reconnect"),
        (Act::Reload, Phase::LoadFailed | Phase::Reconnecting | Phase::Lost) => None,
        (Act::Reload, _) => Some("No game of ick's is up to reload"),
        (Act::Stop, Phase::Starting | Phase::Stalled | Phase::WaitingForMap | Phase::LoadFailed | Phase::Reconnecting | Phase::Lost | Phase::RetryDue) => None,
        (Act::Stop, _) => Some("Nothing is running"),
        (Act::LocateH2, _) => None,
    }
}

/// Why Retry cannot run now. `start` is `Request::StartOwn`'s refusal,
/// `replace` the map resolver's, `running` a game paired or Studio's own
/// game up. A game that exited is started again whatever process is
/// left; a game still up on its menu is Reload's, which ends it first.
pub(super) fn retry_off(
    phase: Phase,
    start: Option<&'static str>,
    replace: Option<&'static str>,
    running: bool,
) -> Option<&'static str> {
    match phase {
        Phase::Reconnecting | Phase::Lost | Phase::LoadFailed => None,
        Phase::Exited => start.or(replace),
        _ => start.or(replace).or_else(|| running.then_some("Stop the running game first")),
    }
}

/// Why `o` cannot run now: its phase, then the session's refusal.
fn offer_off<'a>(s: &Screen<'a>, o: Offer) -> Option<&'a str> {
    phase_off(s.phase, o.act).or(match o.act {
        Act::Retry => s.retry_off,
        Act::Reload => s.reload_off,
        Act::Reconnect | Act::Stop | Act::LocateH2 => None,
    })
}

/// "Waiting for the map . ascension . attempt 2 . host": the phase, map,
/// attempt and host in one line.
pub(super) fn context_line(phase: Phase, map: Option<&str>, run: &Record) -> String {
    let current = run.current.as_ref();
    let mut parts = vec![phase.label().to_owned()];
    if let Some(map) = current.map(|c| c.map.as_str()).or(map).filter(|m| !m.is_empty()) {
        parts.push(map.to_owned());
    }
    if let Some(c) = current {
        parts.push(format!("attempt {}", c.attempt));
        parts.push(c.host.clone());
    }
    parts.join(" \u{b7} ")
}

/// Where the log of what the screen shows is.
fn log_of<'a>(s: &'a Screen<'_>) -> Option<&'a Path> {
    if let Recovery::Crashed(c) = s.recovery
        && let Some(log) = &c.log
    {
        return Some(log.as_path());
    }
    s.run
        .current
        .as_ref()
        .and_then(|r| r.log.as_deref())
        .or_else(|| s.run.first_failure.as_ref().and_then(|f| f.log.as_deref()))
}

/// What **Copy details** copies: the phase line, the reason, the run, the
/// first failure with its tail and, for a crash, the log's tail and report.
pub(super) fn details_text(s: &Screen<'_>) -> String {
    let mut out = vec![context_line(s.phase, s.map, s.run)];
    if let Some(why) = s.recovery.reason() {
        out.push(why);
    }
    if let Some(run) = &s.run.current {
        out.push(run.line());
        if let Some(log) = &run.log {
            out.push(format!("the game's log: {}", log.display()));
        }
    }
    if let Some(first) = &s.run.first_failure {
        out.push(format!("first failure: {}", first.why));
        if let Some(run) = &first.run {
            out.push(run.line());
        }
        out.extend(first.tail.iter().map(|l| format!("  {l}")));
    }
    if let Recovery::Crashed(c) = s.recovery {
        out.push(log_text(c));
    }
    out.join("\n")
}

/// The screen's text column: `[left inset, width]` inside a `w`-wide
/// World. Narrow panes keep small insets.
pub(super) fn column(w: f32) -> [f32; 2] {
    let margin = (w * 0.06).clamp(6.0, 24.0);
    let width = (w - 2.0 * margin).clamp(1.0, 620.0);
    let left = ((w - width) * 0.5).max(0.0).round();
    [left, width]
}

/// Draw the screen over `[x, y, w, h]`, inside a pane of exactly that
/// rectangle that scrolls when it holds more than fits. Answers what was
/// clicked. Draws nothing for `Recovery::None`. The cursor ends where it
/// began: the caller settles the window.
pub(super) fn draw(ui: &Ui, [x, y, w, h]: [f32; 4], s: &Screen<'_>) -> Option<Act> {
    let r = s.recovery;
    if matches!(r, Recovery::None) || w < 8.0 || h < 8.0 {
        return None;
    }
    let back = ui.cursor_screen_pos();
    let mut act = None;
    let flags = WindowFlags::NO_BACKGROUND | WindowFlags::NO_SAVED_SETTINGS;
    theme::placed_pane(ui, "world-recovery", [x, y], [w, h], flags, ChildFlags::NONE, || {
        act = body(ui, w, h, s);
    });
    ui.set_cursor_screen_pos(back);
    act
}

thread_local! {
    /// The height the card's rows asked for last frame, to centre it this
    /// frame.
    static CARD_H: Cell<f32> = const { Cell::new(0.0) };
}

/// The card's inset: a dialog body's, smaller in a short pane.
pub(super) fn card_pad(compact: bool) -> [f32; 2] {
    if compact { [theme::GAP; 2] } else { theme::WINDOW_PADDING }
}

/// The card's top inside a pane `h` tall for a card `card_h` tall: a
/// little above the middle, and near the top in a short pane or for a card
/// taller than the pane, which then scrolls.
pub(super) fn card_top(h: f32, card_h: f32, compact: bool) -> f32 {
    if compact {
        return 8.0;
    }
    ((h - card_h) * 0.45).round().max(8.0)
}

/// The one card, centred in the World: everything the screen says, drawn
/// once.
fn body(ui: &Ui, w: f32, h: f32, s: &Screen<'_>) -> Option<Act> {
    let compact = h < COMPACT_H;
    let [left, width] = column(w);
    let top = card_top(h, CARD_H.with(Cell::get), compact);
    let [ox, oy] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([ox + left, oy + top]);
    let pad = card_pad(compact);
    let mut act = None;
    // The card's face and inset, pushed in the World's window and popped
    // there once the card ends (last pushed first): ImGui refuses a style
    // popped inside a child window it was not pushed in.
    let (bg, edge, round, inset) = (
        ui.push_style_color(StyleColor::ChildBg, theme::POPUP),
        ui.push_style_color(StyleColor::Border, theme::RULE_STRONG),
        ui.push_style_var(StyleVar::ChildRounding(theme::CONTAINER_R)),
        ui.push_style_var(StyleVar::WindowPadding(pad)),
    );
    let flags = ChildFlags::BORDERS | ChildFlags::AUTO_RESIZE_Y | ChildFlags::ALWAYS_USE_WINDOW_PADDING;
    crate::theme::scroll_region(ui, CARD_ID, [width, 0.0], dear_imgui_rs::WindowFlags::empty(), flags, "the recovery card", || {
        let _face = theme::panel_face(ui);
        act = card(ui, s, compact, (width - 2.0 * pad[0]).max(1.0));
        // The height the card asks for, measured this frame as AUTO_RESIZE_Y
        // will size it next frame: its rows and the inset below them. The
        // child's own rect lags a frame behind its rows, and centring on
        // it would slide the card for two frames.
        let rows_end = ui.cursor_pos()[1] - ui.clone_style().item_spacing()[1];
        CARD_H.with(|c| c.set(rows_end + pad[1]));
    });
    drop(inset);
    drop(round);
    drop(edge);
    drop(bg);
    act
}

/// The card's id: one per screen.
pub(super) const CARD_ID: &str = "##world-recovery-card";

/// The card's rows: the title, the reason and the state's lines, the
/// actions, where the start is, and **Technical details** folded.
fn card(ui: &Ui, s: &Screen<'_>, compact: bool, width: f32) -> Option<Act> {
    // Every line wraps at the card's edge.
    let _wrap = ui.push_text_wrap_pos(0.0);
    head(ui, s, compact, width);
    theme::gap_after_item(ui, theme::GAP);
    // The way out comes before the details, so it is in view in any pane.
    let act = actions(ui, s);
    let context = context_line(s.phase, s.map, s.run);
    if compact {
        ui.text_disabled(theme::fit(ui, &context, width));
    } else {
        ui.text_disabled(context);
    }
    technical(ui, s);
    act
}

/// The card's title, a size up as a dialog's.
fn title(ui: &Ui, colour: [f32; 4], text: &str) {
    let _font = ui.push_font_with_size(None, ui.text_line_height() + 3.0);
    ui.text_colored(colour, text);
}

/// How long a reason the card shows; the whole of it is under
/// **Technical details**.
const REASON_CHARS: usize = 200;

/// The reason as the card shows it: its first line, cut at a word before
/// [`REASON_CHARS`]; and whether anything was left out.
pub(super) fn clip_reason(text: &str) -> (String, bool) {
    let line = text.lines().next().unwrap_or("").trim_end();
    let more_lines = line.len() != text.trim_end().len();
    if line.chars().count() <= REASON_CHARS {
        return (line.to_owned(), more_lines);
    }
    let end = line.char_indices().nth(REASON_CHARS).map_or(line.len(), |(i, _)| i);
    let head = &line[..end];
    let head = head.rfind(' ').filter(|&i| i > REASON_CHARS / 2).map_or(head, |i| &head[..i]);
    (format!("{}\u{2026}", head.trim_end_matches([',', ';', ':', ' '])), true)
}

/// The reason under the title, clipped ([`clip_reason`]): wrapped, or on
/// one line with it on hover in a compact card.
fn why(ui: &Ui, text: &str, compact: bool, width: f32) {
    let text = crate::plain::shown(text);
    let text = &*text;
    let (shown, _) = clip_reason(text);
    if compact {
        ui.text(theme::fit(ui, &shown, width));
        tips::says(ui, &shown);
    } else {
        ui.text(&shown);
    }
}

/// The sentence of an older-`h2` reason, wherever it sits in `reason`
/// (after "starting <h2>: " for a refused start).
pub(super) fn older_sentence(reason: &str) -> &str {
    reason.find(h2_settings::OLDER_MARK).map_or(reason, |i| &reason[i..])
}

/// The title, the reason and the state's own lines.
fn head(ui: &Ui, s: &Screen<'_>, compact: bool, width: f32) {
    // An h2 older than Studio: one sentence and the one fix, whatever the
    // exit looked like.
    if names_older_h2(s.recovery)
        && let Some(reason) = s.recovery.reason()
    {
        title(ui, theme::ERROR, "Live World couldn't start");
        why(ui, older_sentence(&reason), compact, width);
        if !compact {
            ui.text_disabled(h2_settings::REBUILD);
        }
        return;
    }
    match s.recovery {
        Recovery::None => {}
        Recovery::Building(b) => {
            title(ui, theme::TEXT, &format!("Building {} into {}\u{2026}", b.package, b.level));
            ui.text_disabled(format!("{} so far. The game starts with it.", rec::seconds(b.elapsed)));
        }
        Recovery::Starting(st) => {
            starting(ui, st, compact);
            if let Some(after) = &st.after {
                why(ui, &format!("The last game stopped: {after}"), compact, width);
            }
            if let Some(line) = s.busy {
                why(ui, line, compact, width);
            }
        }
        Recovery::Retrying { why: last, elapsed, slow } => {
            // Stalled: no game process runs, so this is no start under way.
            if *slow {
                title(ui, theme::WARN, "The live view didn't start");
            } else {
                title(ui, theme::TEXT, "Starting the live view again\u{2026}");
            }
            why(ui, &format!("Last attempt: {last}"), compact, width);
            if *slow {
                ui.text_colored(theme::WARN, format!("No game has started after {}.", rec::seconds(*elapsed)));
            } else {
                ui.text_disabled(format!("{} so far", rec::seconds(*elapsed)));
            }
        }
        Recovery::Restarting { why: w, restarts, max, backoff, due_in } => {
            title(ui, theme::WARN, "The game stopped. Restarting\u{2026}");
            why(ui, w, compact, width);
            ui.text_disabled(format!(
                "Restart {restarts} of {max}, {} after the exit; starting in {}.",
                rec::seconds(*backoff),
                rec::seconds(*due_in),
            ));
        }
        Recovery::Reconnecting { why: w, elapsed, gives_up_in } => {
            title(ui, theme::WARN, "The link to the game dropped");
            why(ui, w, compact, width);
            let game = if s.own_game { "ick's game is still running" } else { "The game may still be running" };
            ui.text_disabled(format!(
                "{game}. Reconnecting for {}; ick gives up in {}.",
                rec::seconds(*elapsed),
                rec::seconds(*gives_up_in),
            ));
        }
        Recovery::Waiting { why: w, elapsed, load } => {
            title(ui, theme::TEXT, "Waiting for the game…");
            why(ui, w, compact, width);
            let busy = load.as_deref().map_or_else(|| "The game answers but is busy".to_owned(), |l| format!("The game is loading its level: {l}"));
            ui.text_disabled(format!("{busy}. Waiting {}; the live view resumes by itself.", rec::seconds(*elapsed)));
        }
        Recovery::Lost { why: w } => {
            title(ui, theme::ERROR, "The live view was lost");
            why(ui, w, compact, width);
            ui.text_disabled(if s.own_game {
                "ick's game is still running; its link was given up."
            } else {
                "The link was given up; the game may still be running."
            });
        }
        Recovery::Failed { why: w } => {
            title(ui, theme::ERROR, "Live World couldn't start");
            why(ui, w, compact, width);
        }
        Recovery::LoadFailed { why: w } => {
            title(ui, theme::ERROR, "The level didn't load");
            why(ui, w, compact, width);
            ui.text_disabled("The game is still running, on its menu.");
        }
        Recovery::Crashed(c) => crashed_head(ui, c, compact, width),
        Recovery::Stopped => {
            title(ui, theme::TEXT, "The live view is stopped");
            ui.text_disabled("It stays stopped until you start it.");
        }
    }
}

fn starting(ui: &Ui, s: &Starting, compact: bool) {
    title(ui, theme::TEXT, &starting_title(s));
    let load = |step: Step| match (step, s.load.as_deref()) {
        (Step::Load, Some(load)) => format!("{} \u{b7} {load}", step.label()),
        _ => step.label().to_owned(),
    };
    if compact {
        // A short pane: the step under way and the time so far.
        ui.text_disabled(format!("{} \u{b7} {}", load(s.step), rec::seconds(s.elapsed)));
    } else {
        ui.text_disabled(format!("{} so far", rec::seconds(s.elapsed)));
        let line = ui.text_line_height();
        for step in Step::ALL {
            let state = rec::step_state(step, s.step);
            let colour = match state {
                "done" => theme::OK,
                "active" => theme::ACCENT,
                _ => theme::DIM,
            };
            let [cx, cy] = ui.cursor_screen_pos();
            let radius = 4.0;
            ui.get_window_draw_list()
                .add_circle([cx + radius, cy + line * 0.5], radius, colour)
                .filled(state != "pending")
                .build();
            ui.set_cursor_screen_pos([cx + 3.0 * radius + 6.0, cy]);
            ui.text_colored(if state == "pending" { theme::DIM } else { theme::TEXT }, load(step));
        }
    }
    if let Some(slow) = &s.slow {
        ui.text_colored(theme::WARN, format!("This is taking longer than usual: waiting for {slow}."));
    }
}


/// A first start names its level; a reload names what the edit changed
/// that the game takes only at a load.
pub(super) fn starting_title(s: &Starting) -> String {
    match s.reload.as_deref() {
        Some("") => "Reloading the level\u{2026}".to_owned(),
        Some(what) => format!("Reloading because you changed {what}\u{2026}"),
        None => format!("Starting the live view of {}", s.level),
    }
}

/// The game has stopped answering while its picture shows: one line along
/// the top of the World, over the picture, saying for how long and why
/// (`play::recovery::busy`), so a still frame is never silent.
pub(crate) fn busy(ui: &Ui, [x, y, w, _h]: [f32; 4], line: &str) {
    let pad = theme::WINDOW_PADDING;
    let text = theme::fit(ui, line, (w - 2.0 * pad[0] - 16.0).max(1.0));
    let [tw, th] = ui.calc_text_size(&text);
    let size = [tw + 2.0 * pad[0], th + 2.0 * pad[1]];
    let at = [(x + (w - size[0]).max(0.0) * 0.5).round(), (y + 8.0).round()];
    let draw = ui.get_window_draw_list();
    draw.add_rect(at, [at[0] + size[0], at[1] + size[1]], theme::faded(theme::BG, 0.88))
        .filled(true)
        .rounding(theme::CONTAINER_R)
        .build();
    // Calm: a busy game is waited for, so the line is no warning.
    draw.add_rect(at, [at[0] + size[0], at[1] + size[1]], theme::LINE).rounding(theme::CONTAINER_R).build();
    let text_at = [at[0] + pad[0], at[1] + pad[1]];
    draw.add_text(text_at, theme::DIM, &text);
    controls::record_overlay(&text, text_at, [tw, th]);
}
/// What **More** holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum More {
    Act(Act),
    Copy,
    OpenLog,
    OpenReport,
    CopyLogPath,
    CopyReportPath,
    /// A shell command to copy (how to build `h2`).
    CopyCommand(&'static str),
}

/// An **Open log** or **Open crash report** that did not open: the file
/// and why. The screen says so beside the actions, with **Copy file
/// path**, while that file is the one it shows; a later open that works,
/// or **Dismiss**, drops it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct OpenFailed {
    path: PathBuf,
    why: String,
}

thread_local! {
    /// The screen's last failed open (view state of the screen alone).
    static OPEN_FAILED: RefCell<Option<OpenFailed>> = const { RefCell::new(None) };
}

/// The primary action, **Stop** while something runs, and **More**,
/// wrapping at the column's edge.
fn actions(ui: &Ui, s: &Screen<'_>) -> Option<Act> {
    let mut act = None;
    let mut more = None;
    let log = log_of(s);
    let report = match s.recovery {
        Recovery::Crashed(c) => c.report.as_ref(),
        _ => None,
    };
    let mut rows: Vec<MenuRow<More>> = alternatives(s.phase, s.own_game)
        .into_iter()
        .map(|o| MenuItem::new(More::Act(o.act), o.id, icon::PLAY, o.label, "End ick's game and start the level again").off(offer_off(s, o)).row())
        .collect();
    rows.push(MenuItem::new(More::Copy, "world-recovery-copy-details", icon::COPY, "Copy details", "The phase, the reason, the run, the first failure and the log's last lines").row());
    // No h2, or one older than Studio: the reason is one sentence; the
    // commands that make one are here, whole and copyable.
    if names_no_h2(s.recovery) || names_older_h2(s.recovery) {
        use crate::play::launch::{H2_BUILD, H2_INSTALL};
        rows.push(MenuItem::new(More::CopyCommand(H2_BUILD), "world-recovery-copy-build", icon::COPY, "Copy build command", H2_BUILD).row());
        rows.push(MenuItem::new(More::CopyCommand(H2_INSTALL), "world-recovery-copy-install", icon::COPY, "Copy install command", H2_INSTALL).row());
    }
    // Each file can be opened, and its path copied wherever it cannot.
    if let Some(log) = log {
        rows.push(MenuItem::new(More::OpenLog, "world-recovery-open-log", icon::LOG, "Open log", log.display().to_string()).off(open_off(log)).row());
        rows.push(MenuItem::new(More::CopyLogPath, "world-recovery-copy-log-path", icon::COPY, "Copy log path", log.display().to_string()).row());
    }
    if let Some(report) = report {
        rows.push(MenuItem::new(More::OpenReport, "world-recovery-open-report", icon::FILE, "Open crash report", report.path.display().to_string()).off(open_off(&report.path)).row());
        rows.push(MenuItem::new(More::CopyReportPath, "world-recovery-copy-report-path", icon::COPY, "Copy crash report path", report.path.display().to_string()).row());
    }
    action_group(ui, |g| {
        if let Some(o) = primary(s.recovery, s.phase)
            && tips::told(g.ui(), g.primary_action_off(o.label, o.id, offer_off(s, o)), o.act.does())
        {
            act = Some(o.act);
        }
        if phase_off(s.phase, Act::Stop).is_none() && tips::told_key(g.ui(), g.action_off("Stop", "world-stop", None), Act::Stop.does(), Bound::Panel(super::STOP)) {
            act = Some(Act::Stop);
        }
        more = g.item(controls::menu_width(ui, "More"), |ui| {
            controls::menu(ui, "More", "world-recovery-more", "Other ways out and the details")
                .and_then(|_list| controls::rich_rows(ui, &rows, false))
        });
    });
    match more {
        Some(More::Act(a)) => act = Some(a),
        Some(More::Copy) => {
            crate::ui::console::copy_text(ui, &details_text(s));
            crate::ui::toast::push("Copied");
        }
        Some(More::OpenLog) => {
            if let Some(log) = log {
                open_noting(log);
            }
        }
        Some(More::OpenReport) => {
            if let Some(report) = report {
                open_noting(&report.path);
            }
        }
        Some(More::CopyLogPath) => {
            if let Some(log) = log {
                copy_path(ui, log);
            }
        }
        Some(More::CopyReportPath) => {
            if let Some(report) = report {
                copy_path(ui, &report.path);
            }
        }
        Some(More::CopyCommand(command)) => {
            crate::ui::console::copy_text(ui, command);
            crate::ui::toast::push("Copied command");
        }
        None => {}
    }
    open_failed(ui, &[log, report.map(|r| r.path.as_path())]);
    act
}

fn copy_path(ui: &Ui, path: &Path) {
    crate::ui::console::copy_text(ui, &path.display().to_string());
    crate::ui::toast::push("Copied file path");
}

/// Open `path`; a failure is kept to show beside the actions, a success
/// drops the last one.
fn open_noting(path: &Path) {
    let failed = open(path).err().map(|why| OpenFailed { path: path.to_path_buf(), why });
    OPEN_FAILED.with(|f| *f.borrow_mut() = failed);
}

/// The last failed open, under the actions, while its file is one of
/// `shown` (the screen's log and crash report): what did not open and why,
/// **Copy file path** and **Dismiss**.
fn open_failed(ui: &Ui, shown: &[Option<&Path>]) {
    let Some(f) = OPEN_FAILED.with(|f| f.borrow().clone()) else {
        return;
    };
    if !shown.iter().flatten().any(|p| *p == f.path.as_path()) {
        return;
    }
    crate::ui::message::line(ui, "world-recovery-open-failed", &open_failed_line(&f.path, &f.why), theme::ERROR);
    let (copy, dismiss) = action_group(ui, |g| {
        (tips::told(g.ui(), g.action_off("Copy file path", "world-recovery-copy-path", None), "Copies where the file is, to open it another way"),
         tips::told(g.ui(), g.ghost("Dismiss", "world-recovery-open-dismiss"), "Puts this message away"))
    });
    if copy {
        copy_path(ui, &f.path);
    }
    if dismiss {
        OPEN_FAILED.with(|f| *f.borrow_mut() = None);
    }
}

/// What the screen says when a file did not open.
fn open_failed_line(path: &Path, why: &str) -> String {
    format!("Could not open {}: {why}", path.display())
}

fn crashed_head(ui: &Ui, c: &Crashed, compact: bool, width: f32) {
    let heading = if c.signal.is_some() { "The game crashed" } else { "The game stopped" };
    title(ui, theme::ERROR, heading);
    why(ui, crash_reason(&c.why), compact, width);
    let mut meta = Vec::new();
    if let Some(how) = rec::how(c.code, c.signal) {
        meta.push(if c.signal.is_some() { format!("Stopped by {how}") } else { format!("Exited with {how}") });
    }
    if c.restarts > 0 {
        meta.push(format!("restarted {} of {} times on its own; it is not restarted again", c.restarts, exit::MAX_RESTARTS));
    }
    if !meta.is_empty() {
        ui.text_disabled(meta.join(" \u{b7} "));
    }
}

/// A crash's reason without the "The game exited with code 1: " the line
/// under it says.
pub(super) fn crash_reason(why: &str) -> &str {
    match why.split_once(": ") {
        Some((how, rest)) if how.starts_with("The game exited") || how.starts_with("The game was stopped by signal") => rest,
        _ => why,
    }
}

/// What **Technical details** holds, folded: the whole reason when the
/// card cut it, the first failure when it is not the reason shown, the
/// log's last lines, the crash report's frames and where the log is.
fn technical(ui: &Ui, s: &Screen<'_>) {
    // A start under way has nothing gone wrong to explain.
    if matches!(s.recovery, Recovery::Building(_) | Recovery::Starting(_)) {
        return;
    }
    let reason = s.recovery.reason();
    let crash: Option<&Crashed> = match s.recovery {
        Recovery::Crashed(c) => Some(&**c),
        _ => None,
    };
    let first = s.run.first_failure.as_ref();
    let first_line = first.filter(|f| reason.as_deref() != Some(f.why.as_str()));
    let first_tail = first.map_or(&[][..], |f| f.tail.as_slice());
    let tail = crash.map(|c| c.tail.as_slice()).filter(|t| !t.is_empty()).unwrap_or(first_tail);
    let report = crash.and_then(|c| c.report.as_ref());
    let log = log_of(s);
    let whole = reason.as_deref().filter(|r| clip_reason(r).1);
    if whole.is_none() && first_line.is_none() && tail.is_empty() && report.is_none() && log.is_none() {
        return;
    }
    if !theme::fold(ui, "Technical details##world-recovery-details", false) {
        return;
    }
    if let Some(r) = whole {
        ui.text_colored(theme::DIM, r);
    }
    if let Some(f) = first_line {
        let id = f.run.as_ref().map(|r| format!(" (run {})", r.id)).unwrap_or_default();
        ui.text_colored(theme::DIM, format!("First failure{id}: {}", f.why));
    }
    if !tail.is_empty() {
        ui.text_disabled("The log's last lines");
        for l in &tail[tail.len().saturating_sub(TAIL_SHOWN)..] {
            ui.text_colored(theme::DIM, l);
        }
    }
    if let Some(report) = report {
        ui.spacing();
        let name = report.path.file_name().map_or_else(|| report.path.display().to_string(), |n| n.to_string_lossy().into_owned());
        ui.text_disabled(match &report.exception {
            Some(e) => format!("Crash report {name}: {e}"),
            None => format!("Crash report {name}"),
        });
        for f in report.frames.iter().take(FRAMES_SHOWN) {
            ui.text_colored(theme::DIM, f);
        }
    }
    if let Some(log) = log {
        ui.text_disabled(format!("The game's log: {}", log.display()));
    }
}

/// The reason, the log's tail, where the log is, and the crash report's
/// frames.
pub(super) fn log_text(c: &Crashed) -> String {
    let mut out = vec![c.why.clone()];
    out.extend(c.tail.iter().cloned());
    if let Some(log) = &c.log {
        out.push(format!("the game's log: {}", log.display()));
    }
    if let Some(report) = &c.report {
        out.push(format!("crash report: {}", report.path.display()));
        if let Some(e) = &report.exception {
            out.push(e.clone());
        }
        out.extend(report.frames.iter().cloned());
    }
    out.join("\n")
}

fn open_off(path: &Path) -> Option<&'static str> {
    if !cfg!(target_os = "macos") {
        Some("Opening files is macOS only")
    } else if !path.exists() {
        Some("The file is gone")
    } else {
        None
    }
}

/// Open `path` with the system's opener and wait for its answer: a file
/// gone since the menu drew, an opener that does not run or one that
/// refuses (no app for the file) says why.
fn open(path: &Path) -> Result<(), String> {
    if let Some(why) = open_off(path) {
        return Err(why.to_owned());
    }
    let out = std::process::Command::new("open")
        .arg(path)
        .output()
        .map_err(|e| format!("the opener did not run: {e}"))?;
    opener_answer(out.status.success(), out.status.code(), &String::from_utf8_lossy(&out.stderr))
}

/// What the opener's exit means: nothing when it succeeded, else its own
/// first line, else its status.
fn opener_answer(success: bool, code: Option<i32>, stderr: &str) -> Result<(), String> {
    if success {
        return Ok(());
    }
    match stderr.lines().map(str::trim).find(|l| !l.is_empty()) {
        Some(line) => Err(line.to_owned()),
        None => Err(match code {
            Some(c) => format!("the opener exited with status {c}"),
            None => "the opener was stopped by a signal".to_owned(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::crash_report::CrashReport;

    #[test]
    fn copy_log_holds_the_reason_the_tail_the_log_and_the_frames() {
        let c = Crashed {
            code: None,
            signal: Some(6),
            why: "The game was stopped by signal 6 (SIGABRT): boom".into(),
            tail: vec!["boot".into(), "boom".into()],
            log: Some("/tmp/play-1.log".into()),
            report: Some(CrashReport { path: "/r/h2-1.ips".into(), frames: vec!["abort".into()], exception: Some("EXC_CRASH (SIGABRT)".into()) }),
            restarts: 1,
            gave_up: true,
        };
        assert_eq!(
            log_text(&c),
            "The game was stopped by signal 6 (SIGABRT): boom\nboot\nboom\nthe game's log: /tmp/play-1.log\ncrash report: /r/h2-1.ips\nEXC_CRASH (SIGABRT)\nabort"
        );
    }

    fn record() -> Record {
        let mut r = Record::default();
        r.begin(crate::play::run::Run {
            id: 2,
            host: "mac".into(),
            pid: Some(9),
            build: "h2".into(),
            map: "ascension".into(),
            log: Some("/tmp/play-2.log".into()),
            attempt: 1,
        });
        r
    }

    #[test]
    fn the_context_line_names_phase_map_attempt_and_host() {
        let r = record();
        assert_eq!(context_line(Phase::WaitingForMap, None, &r), "Waiting for the map \u{b7} ascension \u{b7} attempt 1 \u{b7} mac");
        assert_eq!(context_line(Phase::Stopped, Some("zanzibar"), &Record::default()), "Stopped \u{b7} zanzibar");
    }

    #[test]
    fn each_phase_offers_the_buttons_that_fit_it() {
        assert_eq!(phase_off(Phase::Exited, Act::Retry), None);
        assert!(phase_off(Phase::Exited, Act::Reconnect).is_some());
        assert!(phase_off(Phase::Exited, Act::Stop).is_some());
        // A dropped link: reconnect it or stop; Retry is no second way to
        // reconnect.
        assert_eq!(phase_off(Phase::Reconnecting, Act::Reconnect), None);
        assert_eq!(phase_off(Phase::Reconnecting, Act::Stop), None);
        assert!(phase_off(Phase::Reconnecting, Act::Retry).is_some());
        // A stop on purpose is left by Retry alone.
        assert_eq!(phase_off(Phase::Stopped, Act::Retry), None);
        assert!(phase_off(Phase::Stopped, Act::Stop).is_some());
        assert_eq!(phase_off(Phase::Starting, Act::Stop), None);
    }

    /// A level that fell back to the menu is no exit: Stop stays on and the
    /// way out is Reload level, which ends the game first.
    #[test]
    fn a_failed_level_load_offers_reload_and_keeps_stop() {
        let r = Recovery::LoadFailed { why: "ascension did not open in the live view".into() };
        assert_eq!(primary(&r, Phase::LoadFailed), Some(offer(Act::Reload, "Reload level", "world-reload")));
        assert_eq!(phase_off(Phase::LoadFailed, Act::Stop), None);
        assert_eq!(phase_off(Phase::LoadFailed, Act::Reload), None);
        assert!(phase_off(Phase::LoadFailed, Act::Retry).is_some());
        assert_eq!(retry_off(Phase::LoadFailed, Some("busy"), None, true), None);
        // A failed start with no game left is Restart game, with no Stop.
        let failed = Recovery::Failed { why: "h2 not found".into() };
        assert_eq!(primary(&failed, Phase::Exited).map(|o| (o.act, o.label)), Some((Act::Retry, "Restart game")));
        assert!(phase_off(Phase::Exited, Act::Reload).is_some());
    }

    /// A start that found no h2 offers Locate h2… where a retry would be,
    /// since a retry cannot find it either.
    #[test]
    fn a_start_with_no_h2_offers_locate_h2_not_a_retry() {
        let no_h2 = Recovery::Failed { why: crate::play::launch::NO_H2.into() };
        assert!(names_no_h2(&no_h2));
        let locate = Some(offer(Act::LocateH2, "Locate h2\u{2026}", "world-locate-h2"));
        for phase in [Phase::Exited, Phase::Stopped, Phase::Idle, Phase::RetryDue, Phase::Stalled] {
            assert_eq!(primary(&no_h2, phase), locate, "{phase:?}");
        }
        // The same reason carried by a retry that stalled.
        let stalled = Recovery::Retrying { why: crate::play::launch::NO_H2.into(), elapsed: rec::SLOW, slow: true };
        assert_eq!(primary(&stalled, Phase::Stalled), locate);
        // A game still up is reconnected or reloaded, whatever the reason.
        assert_eq!(primary(&no_h2, Phase::LoadFailed).map(|o| o.act), Some(Act::Reload));
        assert_eq!(primary(&no_h2, Phase::Starting), None);
        // The message names the action it offers.
        assert!(crate::play::launch::NO_H2.contains("Locate h2\u{2026}"));
        assert!(!names_no_h2(&Recovery::Failed { why: "h2 not found".into() }));
    }

    /// Each phase has one primary action; a dropped link's other way out
    /// is in More.
    #[test]
    fn each_phase_has_one_primary_action_and_the_rest_in_more() {
        let lost = Recovery::Lost { why: "gone".into() };
        let reconnecting = Recovery::Reconnecting { why: "Broken pipe".into(), elapsed: Default::default(), gives_up_in: Default::default() };
        for (r, phase) in [(&lost, Phase::Lost), (&reconnecting, Phase::Reconnecting)] {
            assert_eq!(primary(r, phase).map(|o| (o.act, o.label)), Some((Act::Reconnect, "Reconnect now")), "{phase:?}");
            assert_eq!(alternatives(phase, true).iter().map(|o| o.act).collect::<Vec<_>>(), [Act::Reload]);
            assert!(alternatives(phase, false).is_empty(), "no own game, nothing to restart");
        }
        assert_eq!(primary(&Recovery::Stopped, Phase::Stopped).map(|o| o.label), Some("Start live view"));
        let due = Recovery::Restarting { why: "x".into(), restarts: 1, max: 1, backoff: Default::default(), due_in: Default::default() };
        assert_eq!(primary(&due, Phase::RetryDue).map(|o| o.label), Some("Restart now"));
        let start = Recovery::Starting(Starting { level: "a".into(), step: Step::Connect, elapsed: Default::default(), slow: None, load: None, reload: None, after: None });
        assert_eq!(primary(&start, Phase::Starting), None);
        assert!(alternatives(Phase::Exited, true).is_empty());
    }

    /// A retry keeps the last reason; once it has started nothing for
    /// `SLOW` it may be asked again.
    #[test]
    fn a_retry_under_way_has_no_action_until_it_stalls() {
        let waiting = Recovery::Retrying { why: "menu".into(), elapsed: Default::default(), slow: false };
        assert_eq!(primary(&waiting, Phase::Starting), None);
        assert_eq!(phase_off(Phase::Starting, Act::Stop), None);
        let stalled = Recovery::Retrying { why: "menu".into(), elapsed: rec::SLOW, slow: true };
        assert_eq!(primary(&stalled, Phase::Starting).map(|o| (o.act, o.label)), Some((Act::Retry, "Try again")));
    }

    /// One frame of `s` in a test window over `rect`: what it answered.
    fn frame(h: &mut crate::headless::Headless, s: &Screen<'_>, rect: [f32; 4]) -> Option<Act> {
        use dear_imgui_rs::Condition;
        let mut act = None;
        h.draw(|ui| {
            ui.window("World###world-recovery-test")
                .size([rect[2] + 40.0, rect[3] + 60.0], Condition::Always)
                .position([0.0, 0.0], Condition::Always)
                .build(|| act = super::draw(ui, rect, s));
        })
        .unwrap();
        act
    }

    /// Draws `s` and clicks `id` (move, press, release): what the screen
    /// answered.
    fn click(h: &mut crate::headless::Headless, s: &Screen<'_>, rect: [f32; 4], id: &str) -> Option<Act> {
        frame(h, s, rect);
        frame(h, s, rect);
        let (_, at) = h.scene.find(id).unwrap_or_else(|e| panic!("no {id}: {e:?}"));
        let mut got = None;
        for down in [false, false, true, false, false] {
            h.mouse(at, down);
            got = got.or(frame(h, s, rect));
        }
        got
    }

    /// A retry that spawned no game after `SLOW` is stalled, not a start
    /// under way: the drawn Try again is enabled and answers Retry, and
    /// Stop is on to cancel it. A launch check's refusal still holds it.
    #[test]
    fn a_stalled_retry_with_no_game_draws_try_again_enabled() {
        use crate::headless::{Headless, ONE_CONTEXT};
        let stalled = Recovery::Retrying { why: "ascension did not open".into(), elapsed: rec::SLOW, slow: true };
        let phase = stalled.phase();
        assert_eq!(phase, Phase::Stalled);
        assert_eq!(phase_off(phase, Act::Retry), None);
        assert_eq!(phase_off(phase, Act::Stop), None);
        assert_eq!(retry_off(phase, None, None, false), None, "nothing runs, nothing to stop first");
        assert_eq!(retry_off(phase, Some("busy"), None, false), Some("busy"), "the launch check still counts");
        // A retry still inside `SLOW` is a start under way: no Try again.
        let waiting = Recovery::Retrying { why: "x".into(), elapsed: Default::default(), slow: false };
        assert_eq!(waiting.phase(), Phase::Starting);
        assert_eq!(primary(&waiting, waiting.phase()), None);

        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1000.0, 800.0], 1.0) else { return };
        let run = Record::default();
        let rect = [20.0, 30.0, 640.0, 480.0];
        let on = Screen { recovery: &stalled, phase, run: &run, map: Some("ascension"), retry_off: retry_off(phase, None, None, false), reload_off: None, own_game: false, busy: None };
        assert_eq!(click(&mut h, &on, rect, "Try again###render-retry"), Some(Act::Retry), "Try again is drawn enabled");
        assert!(h.scene.find("Stop###world-stop").is_ok(), "Stop is drawn");
        let refused = Screen { retry_off: Some("busy"), ..on };
        assert_eq!(click(&mut h, &refused, rect, "Try again###render-retry"), None, "a refused launch draws it disabled");
    }

    /// A start that found no `h2` offers Locate h2 as its one way
    /// out on the screen, not Restart game.
    #[test]
    fn a_missing_h2_draws_locate_h2_not_restart() {
        use crate::headless::{Headless, ONE_CONTEXT};
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1000.0, 800.0], 1.0) else { return };
        let run = Record::default();
        let failed = Recovery::Failed { why: crate::play::launch::NO_H2.into() };
        let s = Screen { recovery: &failed, phase: Phase::Exited, run: &run, map: Some("ascension"), retry_off: None, reload_off: None, own_game: false, busy: None };
        let rect = [20.0, 30.0, 640.0, 480.0];
        assert_eq!(click(&mut h, &s, rect, "Locate h2\u{2026}###world-locate-h2"), Some(Act::LocateH2));
        assert!(h.scene.find("Restart game###render-retry").is_err(), "no second, competing action");
    }

    #[test]
    fn retry_is_not_told_to_stop_a_game_whose_link_is_only_reconnecting() {
        let busy = Some("open a scenario first, and wait for the game link and any playtest to finish");
        for phase in [Phase::Reconnecting, Phase::Lost] {
            assert_eq!(retry_off(phase, busy, None, true), None, "{phase:?}");
        }
        assert_eq!(retry_off(Phase::Exited, None, None, true), None);
        assert_eq!(retry_off(Phase::Exited, busy, None, false), busy);
        assert_eq!(retry_off(Phase::Idle, None, None, true), Some("Stop the running game first"));
        assert_eq!(retry_off(Phase::Idle, None, None, false), None);
    }

    #[test]
    fn copy_details_holds_the_run_the_reason_and_the_first_failure() {
        let mut run = record();
        run.fail("The game was stopped by signal 11", &["boot".into(), "boom".into()], None);
        run.begin(crate::play::run::Run { id: 3, attempt: 1, ..run.current.clone().unwrap() });
        let recovery = Recovery::Failed { why: "h2 not found".into() };
        let s = Screen { recovery: &recovery, phase: Phase::Exited, run: &run, map: Some("ascension"), retry_off: None, reload_off: None, own_game: false, busy: None };
        let text = details_text(&s);
        assert!(text.starts_with("Exited \u{b7} ascension \u{b7} attempt 2 \u{b7} mac\nh2 not found\nrun 3 on mac pid 9, h2, map ascension, attempt 2"), "{text}");
        assert!(text.contains("the game's log: /tmp/play-2.log"));
        assert!(text.contains("first failure: The game was stopped by signal 11\nrun 2 on mac"));
        assert!(text.ends_with("  boot\n  boom"));
        assert_eq!(log_of(&s), Some(Path::new("/tmp/play-2.log")));
    }

    #[test]
    fn the_column_stays_inside_the_world_at_every_size() {
        for w in [240.0, 380.0, 900.0, 1440.0, 12.0] {
            let [left, width] = column(w);
            assert!(left >= 0.0 && left + width <= w + 0.5, "{w}: {left} + {width}");
            assert!(width <= 620.0);
        }
    }

    /// The primary action, Stop and More are drawn inside the World's
    /// rectangle at the smallest float, the default float and a wide pane,
    /// with a long reason and a crash's log.
    #[test]
    fn the_actions_stay_inside_the_world_with_a_long_error() {
        use crate::headless::{Headless, ONE_CONTEXT};
        use dear_imgui_rs::Condition;
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1600.0, 1000.0], 1.0) else { return };
        let why = "ascension did not open in the live view: ".to_owned() + &"the level's cache could not be read ".repeat(12);
        let shown = Recovery::LoadFailed { why };
        let run = record();
        for (w, ht) in [(240.0_f32, 160.0_f32), (380.0, 480.0), (1440.0, 900.0)] {
            let s = Screen { recovery: &shown, phase: Phase::LoadFailed, run: &run, map: Some("ascension"), retry_off: None, reload_off: None, own_game: true, busy: None };
            let rect = [20.0, 30.0, w, ht];
            for _ in 0..2 {
                h.draw(|ui| {
                    ui.window("World###world-recovery-test")
                        .size([w + 40.0, ht + 60.0], Condition::Always)
                        .position([0.0, 0.0], Condition::Always)
                        .build(|| {
                            let _ = super::draw(ui, rect, &s);
                        });
                })
                .unwrap();
            }
            for id in ["Reload level###world-reload", "Stop###world-stop"] {
                let ([x0, y0, x1, y1], _) = h.scene.find(id).unwrap_or_else(|e| panic!("{w}x{ht}: no {id}: {e:?}"));
                assert!(x0 >= rect[0] && x1 <= rect[0] + w, "{w}x{ht}: {id} x {x0}..{x1}");
                assert!(y0 >= rect[1] && y1 <= rect[1] + ht, "{w}x{ht}: {id} y {y0}..{y1}");
            }
        }
    }

    #[test]
    fn a_failed_open_says_why_from_the_openers_answer() {
        assert_eq!(opener_answer(true, Some(0), ""), Ok(()));
        assert_eq!(
            opener_answer(false, Some(1), "\nThe file /tmp/x.ips does not exist.\nmore"),
            Err("The file /tmp/x.ips does not exist.".into())
        );
        assert_eq!(opener_answer(false, Some(1), "  "), Err("the opener exited with status 1".into()));
        assert_eq!(opener_answer(false, None, ""), Err("the opener was stopped by a signal".into()));
        // A file gone since the menu drew is refused before the opener runs.
        let gone = Path::new("/nonexistent/h2-recovery/play-9.log");
        assert!(open(gone).is_err());
        assert_eq!(
            open_failed_line(gone, "The file is gone"),
            "Could not open /nonexistent/h2-recovery/play-9.log: The file is gone"
        );
    }

    /// The game's own words when `--set` names a setting it doesn't have.
    const REFUSAL: &str = "Error: no setting \"game.sandbox\"; there are graphics.fov, graphics.fps, \
        graphics.resolution, graphics.preset, skulls.iron, firefight.pods";

    /// The exit of an `h2` older than Studio, as the World shows it.
    fn old_h2() -> (Recovery, Record) {
        let e = exit::Exited::new(Some(1), None, &format!("boot\n{REFUSAL}\n"), Some(Path::new("/tmp/play-1.log")));
        let mut run = record();
        run.fail(&e.why, &e.tail, e.log.as_deref());
        run.begin(crate::play::run::Run { id: 3, attempt: 2, ..run.current.clone().unwrap() });
        let c = Crashed { code: e.code, signal: None, why: e.why, tail: e.tail, log: e.log, report: None, restarts: 1, gave_up: true };
        (Recovery::Crashed(Box::new(c)), run)
    }

    /// An `h2` older than Studio says so in one sentence and offers
    /// Locate h2…, whether its refusal came back as an exit or Studio
    /// refused the start itself.
    #[test]
    fn an_old_h2_reads_as_one_sentence_with_locate_h2() {
        let (crashed, _) = old_h2();
        let sentence = "This h2 is older than ick: it doesn't know the setting game.sandbox.";
        assert!(names_older_h2(&crashed));
        assert_eq!(primary(&crashed, Phase::Exited), Some(offer(Act::LocateH2, "Locate h2\u{2026}", "world-locate-h2")));
        let reason = crashed.reason().unwrap();
        assert_eq!(older_sentence(&reason), sentence);
        assert!(!clip_reason(&reason).0.contains("there are"), "never the list of settings");
        let refused = Recovery::Failed { why: format!("starting /usr/local/bin/h2: {}", h2_settings::older("game.sandbox")) };
        assert!(names_older_h2(&refused));
        assert_eq!(older_sentence(&refused.reason().unwrap()), sentence);
        assert_eq!(primary(&refused, Phase::Exited).map(|o| o.act), Some(Act::LocateH2));
        // Any other failure keeps its own way out.
        assert!(!names_older_h2(&Recovery::Failed { why: "The game exited with code 1: boom".into() }));
    }

    /// The card shows a reason's first line, cut at a word, and a crash's
    /// reason without the exit code the line under it says.
    #[test]
    fn the_card_shows_a_short_reason() {
        assert_eq!(clip_reason("ascension did not open"), ("ascension did not open".to_owned(), false));
        assert_eq!(clip_reason("first line\nsecond"), ("first line".to_owned(), true));
        let long = "word ".repeat(80);
        let (shown, cut) = clip_reason(&long);
        assert!(cut && shown.ends_with('\u{2026}') && shown.chars().count() <= REASON_CHARS + 1, "{shown}");
        assert_eq!(crash_reason("The game exited with code 1: boom: deep"), "boom: deep");
        assert_eq!(crash_reason("The game was stopped by signal 11 (SIGSEGV): boom"), "boom");
        assert_eq!(crash_reason(&h2_settings::older("game.sandbox")), h2_settings::older("game.sandbox"));
    }

    #[test]
    fn the_card_sits_a_little_above_the_middle_and_scrolls_when_taller() {
        assert_eq!(card_pad(true), [8.0, 8.0]);
        assert_eq!(card_pad(false), [12.0, 8.0]);
        assert_eq!(card_top(600.0, 200.0, false), 180.0);
        assert_eq!(card_top(600.0, 900.0, false), 8.0, "taller than the pane: from the top, scrolling");
        assert_eq!(card_top(200.0, 100.0, true), 8.0, "a short pane starts near the top");
        for (h, card) in [(300.0, 120.0), (900.0, 260.0), (1400.0, 400.0)] {
            assert!(card_top(h, card, false) + card <= h, "{h} {card}");
        }
    }

    /// The failure is drawn once: one card, centred in the World, with the
    /// one way out and the raw log folded under Technical details.
    #[test]
    fn a_failure_draws_one_card_centred_in_the_world() {
        use crate::headless::{Headless, ONE_CONTEXT};
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1600.0, 1000.0], 1.0) else { return };
        let (crashed, run) = old_h2();
        let s = Screen { recovery: &crashed, phase: Phase::Exited, run: &run, map: Some("b20_the_occupation"), retry_off: None, reload_off: None, own_game: false, busy: None };
        let rect = [20.0, 30.0, 1000.0, 700.0];
        for _ in 0..3 {
            frame(&mut h, &s, rect);
        }
        let cards: Vec<_> = h.scene.windows.iter().filter(|w| w.name.contains(CARD_ID)).collect();
        assert_eq!(cards.len(), 1, "one card: {:?}", h.scene.windows.iter().map(|w| &w.name).collect::<Vec<_>>());
        let [x0, y0, x1, y1] = cards[0].rect;
        assert!(x0 >= rect[0] && x1 <= rect[0] + rect[2] && y0 >= rect[1] && y1 <= rect[1] + rect[3], "{:?}", cards[0].rect);
        assert!(((x0 + x1) * 0.5 - (rect[0] + rect[2] * 0.5)).abs() <= 16.0, "centred across: {:?}", cards[0].rect);
        assert!(y0 > rect[1] + 100.0, "centred down, not at the top: {:?}", cards[0].rect);
        let locate = h.scene.items.iter().filter(|i| i.label.contains("###world-locate-h2")).count();
        assert_eq!(locate, 1, "one way out");
        assert!(h.scene.find("Restart game###render-retry").is_err(), "no second, competing action");
        let details = h.scene.find("world-recovery-details").expect("the raw log behind Technical details").0;
        assert!(details[3] <= y1, "inside the card");
        for id in ["world-locate-h2", "world-recovery-more"] {
            let ([bx0, by0, bx1, by1], _) = h.scene.find(id).unwrap_or_else(|e| panic!("no {id}: {e:?}"));
            assert!(bx0 >= x0 && bx1 <= x1 && by0 >= y0 && by1 <= y1, "{id} inside the card");
        }
    }

    #[test]
    fn a_reload_is_titled_by_what_it_is_for() {
        let mut s = Starting { level: "ascension".into(), step: Step::Load, elapsed: Default::default(), slow: None, load: None, reload: None, after: None };
        assert_eq!(starting_title(&s), "Starting the live view of ascension");
        s.reload = Some("sound scenery placements".into());
        assert_eq!(starting_title(&s), "Reloading because you changed sound scenery placements\u{2026}");
        s.reload = Some(String::new());
        assert_eq!(starting_title(&s), "Reloading the level\u{2026}");
    }

    /// The reload card and the not-answering line at the two sizes the
    /// owner checks, 1440 x 900 and 1100 x 760: each line inside the World.
    /// With `H2_STUDIO_SHOT_DIR` set each size is written as a PNG.
    #[test]
    fn the_reload_card_and_the_busy_line_fit_the_world() {
        use crate::headless::{Headless, ONE_CONTEXT};
        use dear_imgui_rs::Condition;
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let run = record();
        let reload = Recovery::Starting(Starting {
            level: "ascension".into(),
            step: Step::Load,
            elapsed: std::time::Duration::from_secs(4),
            slow: None,
            load: Some("loading 45%".into()),
            reload: Some("sound scenery placements".into()),
            after: None,
        });
        let busy = rec::Busy {
            method: "map.reload".into(),
            elapsed: std::time::Duration::from_secs(4),
            why: "it is reloading the level because you changed sound scenery placements".into(),
        };
        let line = busy.line();
        let short = busy.short();
        for size in [[1440.0_f32, 900.0_f32], [1100.0, 760.0]] {
            let Ok(mut h) = Headless::new(size, 1.0) else { return };
            // The World pane of a default layout: the window less its panels.
            let rect = [size[0] * 0.2, 60.0, size[0] * 0.6, size[1] - 120.0];
            let s = Screen { recovery: &reload, phase: Phase::WaitingForMap, run: &run, map: Some("ascension"), retry_off: None, reload_off: None, own_game: true, busy: Some(&short) };
            for _ in 0..2 {
                h.draw(|ui| {
                    ui.window("World###world-reload-test")
                        .size(size, Condition::Always)
                        .position([0.0, 0.0], Condition::Always)
                        .build(|| {
                            let _ = super::draw(ui, rect, &s);
                        });
                })
                .unwrap();
            }
            let ([bx0, by0, bx1, by1], _) = h.scene.find("Stop###world-stop").unwrap_or_else(|e| panic!("{size:?}: no Stop: {e:?}"));
            assert!(bx0 >= rect[0] && bx1 <= rect[0] + rect[2] && by0 >= rect[1] && by1 <= rect[1] + rect[3], "{size:?}: Stop inside the World");
            h.shot().unwrap();
            for _ in 0..2 {
                h.draw(|ui| {
                    ui.window("World###world-busy-test")
                        .size(size, Condition::Always)
                        .position([0.0, 0.0], Condition::Always)
                        .build(|| super::busy(ui, rect, &line));
                })
                .unwrap();
            }
            let drawn = h.overlay.iter().find(|o| o.text.starts_with("The game hasn't answered")).expect("the busy line");
            let [x0, y0, x1, _] = drawn.rect;
            assert!(x0 >= rect[0] && x1 <= rect[0] + rect[2] && y0 >= rect[1], "{size:?}: inside the World");
            h.shot().unwrap();
        }
    }
}
