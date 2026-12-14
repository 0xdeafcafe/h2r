//! The World's status screen, drawn over the World in place of the game's
//! picture (`play::recovery`; docs/apps/studio/game-view.md, "The World's
//! status screen"): the phase, the map, the attempt, the host and the
//! reason, the start's steps, and **Retry**, **Reconnect**, **Stop**,
//! **Copy details** and **Open log**. Only the level's own picture ever
//! shows after it: nothing of an earlier map is held behind it.

use std::path::Path;

use dear_imgui_rs::Ui;

use crate::play::exit;
use crate::play::recovery::{self as rec, Crashed, Phase, Recovery, Starting, Step};
use crate::play::run::Record;
use crate::theme;
use crate::ui::controls;

/// How many of the log's last lines the screen shows.
const TAIL_SHOWN: usize = 10;
/// How many of the crash report's frames the screen shows.
const FRAMES_SHOWN: usize = 8;

/// What the screen asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Act {
    /// Start the game again; with the link reconnecting or lost, open
    /// the link again (the game runs on: no second game).
    Retry,
    /// Open the link to the running game again.
    Reconnect,
    /// End the game and stay stopped.
    Stop,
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
}

/// Why `act` is not offered in `phase`.
pub(super) fn phase_off(phase: Phase, act: Act) -> Option<&'static str> {
    match (act, phase) {
        (Act::Retry, Phase::Exited | Phase::Lost | Phase::Reconnecting | Phase::RetryDue | Phase::Stopped | Phase::Idle) => None,
        (Act::Retry, Phase::Starting | Phase::WaitingForMap) => Some("The game is starting"),
        (Act::Retry, Phase::Live) => Some("The game is live"),
        (Act::Reconnect, Phase::Reconnecting | Phase::Lost) => None,
        (Act::Reconnect, _) => Some("There is no link to reconnect"),
        (Act::Stop, Phase::Starting | Phase::WaitingForMap | Phase::Reconnecting | Phase::Lost | Phase::RetryDue) => None,
        (Act::Stop, _) => Some("Nothing is running"),
    }
}

/// Why Retry cannot run now. `start` is `Request::StartOwn`'s refusal,
/// `replace` the map resolver's, `running` a game paired or Studio's own
/// game up. A link that is reconnecting or lost is retried, not a game
/// started, so nothing refuses it; a game that exited is started again
/// whatever process is left.
pub(super) fn retry_off(
    phase: Phase,
    start: Option<&'static str>,
    replace: Option<&'static str>,
    running: bool,
) -> Option<&'static str> {
    match phase {
        Phase::Reconnecting | Phase::Lost => None,
        Phase::Exited => start.or(replace),
        _ => start.or(replace).or_else(|| running.then_some("Stop the running game first")),
    }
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

/// Draw the screen over `[x, y, w, h]`. Answers what was clicked. Draws
/// nothing for `Recovery::None`. The cursor ends where it began: the
/// caller settles the window.
pub(super) fn draw(ui: &Ui, [x, y, w, h]: [f32; 4], s: &Screen<'_>) -> Option<Act> {
    let r = s.recovery;
    if matches!(r, Recovery::None) || w < 8.0 || h < 8.0 {
        return None;
    }
    let width = (w - 48.0).clamp(1.0, 620.0);
    let left = (x + ((w - width) * 0.5).max(0.0)).round();
    let top = (y + (h * 0.15).min(72.0)).round();
    let back = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([left, top]);
    let mut act = None;
    {
        let _group = ui.begin_group();
        let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + width);
        match r {
            Recovery::None => {}
            Recovery::Starting(st) => starting(ui, st),
            Recovery::Restarting { why, restarts, max, backoff, due_in } => {
                title(ui, theme::WARN, "The game stopped. Restarting\u{2026}");
                ui.text_wrapped(why);
                ui.text_disabled(format!(
                    "Restart {restarts} of {max}, {} after the exit; starting in {}.",
                    rec::seconds(*backoff),
                    rec::seconds(*due_in),
                ));
            }
            Recovery::Reconnecting { why, elapsed, gives_up_in } => {
                title(ui, theme::WARN, "The link to the game dropped");
                ui.text_wrapped(why);
                ui.text_disabled(format!(
                    "The game is still running. Reconnecting for {}; Studio gives up in {}.",
                    rec::seconds(*elapsed),
                    rec::seconds(*gives_up_in),
                ));
            }
            Recovery::Lost { why } => {
                title(ui, theme::ERROR, "The live view was lost");
                ui.text_wrapped(why);
            }
            Recovery::Failed { why } => {
                title(ui, theme::ERROR, "Live World couldn't start");
                ui.text_wrapped(why);
            }
            Recovery::Crashed(c) => crashed_head(ui, c),
            Recovery::Stopped => {
                title(ui, theme::TEXT, "The live view is stopped");
                ui.text_disabled("It stays stopped until you press Retry.");
            }
        }
        ui.text_disabled(context_line(s.phase, s.map, s.run));
        if let Some(first) = &s.run.first_failure
            && first.run.as_ref().map(|f| f.id) != s.run.current.as_ref().map(|c| c.id)
        {
            let id = first.run.as_ref().map(|f| format!("run {}", f.id)).unwrap_or_default();
            ui.text_colored(theme::DIM, format!("First failure ({id}): {}", first.why));
        }
        act = act.or(actions(ui, s));
        if let Recovery::Crashed(c) = r {
            crashed_tail(ui, c);
        }
    }
    ui.set_cursor_screen_pos(back);
    act
}

fn title(ui: &Ui, colour: [f32; 4], text: &str) {
    ui.text_colored(colour, text);
}

fn starting(ui: &Ui, s: &Starting) {
    title(ui, theme::TEXT, &format!("Starting the live view of {}", s.level));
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
        let text = match (step, state, s.load.as_deref()) {
            (Step::Load, "active", Some(load)) => format!("{} \u{b7} {load}", step.label()),
            _ => step.label().to_owned(),
        };
        ui.text_colored(if state == "pending" { theme::DIM } else { theme::TEXT }, text);
    }
    if let Some(slow) = &s.slow {
        ui.text_colored(theme::WARN, format!("This is taking longer than usual: waiting for {slow}."));
    }
}

/// **Retry**, **Reconnect**, **Stop**, **Copy details** and **Open log**.
fn actions(ui: &Ui, s: &Screen<'_>) -> Option<Act> {
    let mut act = None;
    let buttons = [
        (Act::Retry, "Retry", "render-retry"),
        (Act::Reconnect, "Reconnect", "world-reconnect"),
        (Act::Stop, "Stop", "world-stop"),
    ];
    for (which, label, id) in buttons {
        let off = if which == Act::Retry { s.retry_off.or(phase_off(s.phase, which)) } else { phase_off(s.phase, which) };
        if controls::action_off(ui, label, id, off) {
            act = Some(which);
        }
        ui.same_line();
    }
    if controls::action(ui, "Copy details", "world-recovery-copy-details") {
        crate::ui::console::copy_text(ui, &details_text(s));
        crate::ui::toast::push("Copied");
    }
    ui.set_item_tooltip("Copy the phase, the reason, the run, the first failure and the log's last lines");
    if let Some(log) = log_of(s) {
        ui.same_line();
        if controls::action_off(ui, "Open log", "world-recovery-open-log", open_off(log)) {
            open(log);
        }
        ui.set_item_tooltip(log.display().to_string());
    }
    act
}

fn crashed_head(ui: &Ui, c: &Crashed) {
    let heading = if c.signal.is_some() { "The game crashed" } else { "The game stopped" };
    title(ui, theme::ERROR, heading);
    if let Some(how) = rec::how(c.code, c.signal) {
        ui.text_colored(theme::TEXT, if c.signal.is_some() { format!("Stopped by {how}") } else { format!("Exited with {how}") });
    }
    ui.text_wrapped(&c.why);
    if c.restarts > 0 {
        ui.text_disabled(format!(
            "Restarted {} of {} times on its own; it is not restarted again.",
            c.restarts,
            exit::MAX_RESTARTS
        ));
    }
}

/// The log's last lines and the crash report, under the buttons.
fn crashed_tail(ui: &Ui, c: &Crashed) {
    if let Some(report) = &c.report {
        if controls::action_off(ui, "Open crash report", "world-recovery-open-report", open_off(&report.path)) {
            open(&report.path);
        }
        ui.set_item_tooltip(report.path.display().to_string());
    }
    if !c.tail.is_empty() {
        ui.spacing();
        ui.text_disabled("The log's last lines");
        for l in &c.tail[c.tail.len().saturating_sub(TAIL_SHOWN)..] {
            ui.text_colored(theme::DIM, l);
        }
    }
    if let Some(report) = &c.report {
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

fn open(path: &Path) {
    let _ = std::process::Command::new("open").arg(path).spawn();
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
        // A dropped link: reconnect it, retry it (the link, not a second
        // game), or stop.
        assert_eq!(phase_off(Phase::Reconnecting, Act::Reconnect), None);
        assert_eq!(phase_off(Phase::Reconnecting, Act::Stop), None);
        assert_eq!(phase_off(Phase::Reconnecting, Act::Retry), None);
        // A stop on purpose is left by Retry alone.
        assert_eq!(phase_off(Phase::Stopped, Act::Retry), None);
        assert!(phase_off(Phase::Stopped, Act::Stop).is_some());
        assert_eq!(phase_off(Phase::Starting, Act::Stop), None);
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
        let s = Screen { recovery: &recovery, phase: Phase::Exited, run: &run, map: Some("ascension"), retry_off: None };
        let text = details_text(&s);
        assert!(text.starts_with("Exited \u{b7} ascension \u{b7} attempt 2 \u{b7} mac\nh2 not found\nrun 3 on mac pid 9, h2, map ascension, attempt 2"), "{text}");
        assert!(text.contains("the game's log: /tmp/play-2.log"));
        assert!(text.contains("first failure: The game was stopped by signal 11\nrun 2 on mac"));
        assert!(text.ends_with("  boot\n  boom"));
        assert_eq!(log_of(&s), Some(Path::new("/tmp/play-2.log")));
    }
}
