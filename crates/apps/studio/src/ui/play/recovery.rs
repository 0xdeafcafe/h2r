//! The World's loading and recovery screen, drawn over the World in place
//! of the game's picture (`play::recovery`; docs/apps/studio/game-view.md,
//! "The World's loading and recovery screen"): the start's steps and time,
//! the link lost or retried, the restart due and the game that ended, with
//! its log, its crash report and **Restart**.

use std::path::Path;

use dear_imgui_rs::Ui;

use crate::play::exit;
use crate::play::recovery::{self as rec, Crashed, Recovery, Starting, Step};
use crate::theme;
use crate::ui::controls;

/// How many of the log's last lines the screen shows.
const TAIL_SHOWN: usize = 10;
/// How many of the crash report's frames the screen shows.
const FRAMES_SHOWN: usize = 8;

/// What the screen asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Act {
    Restart,
}

/// Draw `r` over `[x, y, w, h]`; `restart_off` is why **Restart** cannot
/// run now. Answers what was clicked. Draws nothing for `Recovery::None`.
/// The cursor ends where it began: the caller settles the window.
pub(super) fn draw(ui: &Ui, [x, y, w, h]: [f32; 4], r: &Recovery, restart_off: Option<&str>) -> Option<Act> {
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
            Recovery::Starting(s) => starting(ui, s),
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
                title(ui, theme::WARN, "The live view stopped answering");
                ui.text_wrapped(why);
                ui.text_disabled(format!(
                    "Reconnecting for {}; Studio gives up in {}.",
                    rec::seconds(*elapsed),
                    rec::seconds(*gives_up_in),
                ));
            }
            Recovery::Lost { why } => {
                title(ui, theme::ERROR, "The live view was lost");
                ui.text_wrapped(why);
                act = restart(ui, restart_off);
            }
            Recovery::Failed { why } => {
                title(ui, theme::ERROR, "Live World couldn't start");
                ui.text_wrapped(why);
                act = restart(ui, restart_off);
            }
            Recovery::Crashed(c) => act = crashed(ui, c, restart_off),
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

fn restart(ui: &Ui, off: Option<&str>) -> Option<Act> {
    controls::action_off(ui, "Restart", "render-retry", off).then_some(Act::Restart)
}

fn crashed(ui: &Ui, c: &Crashed, restart_off: Option<&str>) -> Option<Act> {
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
    let act = restart(ui, restart_off);
    ui.same_line();
    if controls::action(ui, "Copy log", "world-recovery-copy-log") {
        crate::ui::console::copy_text(ui, &log_text(c));
        crate::ui::toast::push("Copied");
    }
    ui.set_item_tooltip("Copy the reason, the log's last lines and the crash report's frames");
    if let Some(log) = &c.log {
        ui.same_line();
        if controls::action_off(ui, "Open log", "world-recovery-open-log", open_off(log)) {
            open(log);
        }
        ui.set_item_tooltip(log.display().to_string());
    }
    if let Some(report) = &c.report {
        ui.same_line();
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
    act
}

/// What **Copy log** copies: the reason, the log's tail, where the log
/// is, and the crash report's frames.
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
}
