//! Studio's log: every line an action or a background step says, the
//! status bar's line and the error the footer keeps. [`App`] writes to it
//! through its own `info`, `error`, `notice`, `log_only` and `log_debug`,
//! which set the tab in front first ([`Log::front`]).
//!
//! It names nothing of [`App`], so the browser build can hold one
//! (docs/apps/studio-web/viewport-desk.md).
//!
//! [`App`]: super::App

use editor_core::Status;
use timeline::host_clock::Instant;

use super::Doc;

/// The log keeps at most this many lines.
pub const LOG_LIMIT: usize = 500;

/// How long the status bar shows an information line before it leaves it
/// to the Console; an error stays while its tab is in front, until a later
/// line supersedes it.
pub const STATUS_INFO_SECS: f64 = 12.0;

/// How long the footer keeps an error nobody opened or dismissed. The Console
/// has it after that.
pub const STATUS_ERROR_SECS: f64 = 30.0;

/// A log line.
#[derive(Clone, Debug, PartialEq)]
pub struct LogLine {
    pub status: Status,
    /// Seconds since the app started.
    pub at: f64,
    /// Kept in the Log only: the status bar never shows it.
    pub quiet: bool,
    /// Detail for debugging (a command line, an index summary): hidden
    /// from the Log unless its filter asks, never in the status bar.
    pub debug: bool,
    /// An error that reports, not refuses: a change done whose result
    /// cannot be kept somewhere (an edit no package line can say,
    /// [`Log::notice`]). `App::perform` does not count it as the action's
    /// refusal.
    pub notice: bool,
    /// The tab in front when it was logged: the status bar shows the line
    /// only while that tab still is (`App::status_bar`).
    pub front: Option<Doc>,
}

/// The lines, and what the status bar and the footer read of them.
#[derive(Debug)]
pub struct Log {
    lines: Vec<LogLine>,
    /// Lines ever logged (the log drops its oldest past [`LOG_LIMIT`]).
    logged: u64,
    /// The newest error line nobody has seen, and when it was last met: the
    /// footer keeps it for [`STATUS_ERROR_SECS`], or until it is opened or
    /// dismissed ([`Self::error_seen`]).
    unseen_error: Option<(String, f64)>,
    /// It tells of the open level: no page without the level shows it.
    unseen_of_level: bool,
    started: Instant,
    /// The tab in front, which each line is marked with.
    pub(super) front: Option<Doc>,
}

impl Default for Log {
    fn default() -> Self {
        Self { lines: Vec::new(), logged: 0, unseen_error: None, unseen_of_level: false, started: Instant::now(), front: None }
    }
}

impl Log {
    pub fn lines(&self) -> &[LogLine] {
        &self.lines
    }

    /// The count of lines ever logged, for [`Self::since`].
    pub fn mark(&self) -> u64 {
        self.logged
    }

    /// The lines logged since the count was `mark`, of those kept.
    pub fn since(&self, mark: u64) -> &[LogLine] {
        let new = (self.logged - mark).min(self.lines.len() as u64) as usize;
        &self.lines[self.lines.len() - new..]
    }

    /// The latest line that is not quiet.
    fn latest(&self) -> Option<&LogLine> {
        self.lines.iter().rev().find(|l| !l.quiet)
    }

    /// The latest line the status bar may show.
    pub fn status(&self) -> Option<&Status> {
        self.latest().map(|l| &l.status)
    }

    /// [`Self::status`] while it is the state of what is in front
    /// (`front`).
    pub fn status_for(&self, front: Option<Doc>) -> Option<&Status> {
        let line = self.latest()?;
        status_current(line, front, self.now()).then_some(&line.status)
    }

    pub fn info(&mut self, msg: impl Into<String>) {
        self.push(Status::Info(msg.into()), false);
    }

    /// A report for the Log alone: the status bar keeps what it showed.
    pub fn log_only(&mut self, msg: impl Into<String>) {
        self.push(Status::Info(msg.into()), true);
    }

    /// A `Debug` line: in the Log only when its filter shows Debug.
    pub fn log_debug(&mut self, msg: impl Into<String>) {
        self.push(Status::Info(msg.into()), true).debug = true;
    }

    /// An error line. The same text twice in a row (a background step that
    /// retries and meets the same refusal) is one line, not many. The
    /// repeat still counts as logged, so `App::perform` sees the refusal of
    /// an action that meets the same one twice.
    pub fn error(&mut self, msg: impl Into<String>) {
        let mut msg = msg.into();
        if msg.trim().is_empty() {
            msg = crate::plain::NO_REASON.to_owned();
        }
        let status = Status::Error(msg);
        if self.lines.last().is_some_and(|l| l.status == status && !l.quiet) {
            self.logged += 1;
            // Met again: it shows again, even when it was dismissed.
            if let Status::Error(e) = status {
                self.unseen_error = Some((e, self.now()));
                self.unseen_of_level = false;
            }
            return;
        }
        self.push(status, false);
    }

    /// An error line that reports and does not refuse: the action it came
    /// from was done, and the line says what of it is not kept.
    pub fn notice(&mut self, msg: impl Into<String>) {
        let msg = crate::plain::error(&msg.into()).into_owned();
        self.push(Status::Error(msg), false).notice = true;
    }

    /// A [`Self::notice`] of the open level: the footer has it only while
    /// the level is in front.
    pub fn level_notice(&mut self, msg: impl Into<String>) {
        self.notice(msg);
        self.unseen_of_level = true;
    }

    /// Whether the error nobody has seen tells of the open level.
    pub fn unseen_is_of_level(&self) -> bool {
        self.unseen_of_level
    }

    /// The newest error the footer shows: until it is opened in the Console
    /// or dismissed ([`Self::error_seen`]), and no longer than
    /// [`STATUS_ERROR_SECS`].
    pub fn unseen_error(&self) -> Option<&str> {
        self.unseen_error_at(self.now())
    }

    fn unseen_error_at(&self, now: f64) -> Option<&str> {
        let (error, at) = self.unseen_error.as_ref()?;
        (now - at <= STATUS_ERROR_SECS).then_some(error)
    }

    /// Seconds since the app started.
    fn now(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    /// The footer's error was opened or dismissed: it leaves the footer
    /// and stays in the Console.
    pub fn error_seen(&mut self) {
        self.unseen_error = None;
    }

    /// Leaves the information lines that start with `start` to the Log
    /// alone.
    pub fn quieten(&mut self, start: &str) {
        for line in &mut self.lines {
            if matches!(&line.status, Status::Info(m) if m.starts_with(start)) {
                line.quiet = true;
            }
        }
    }

    fn push(&mut self, status: Status, quiet: bool) -> &mut LogLine {
        self.logged += 1;
        let at = self.now();
        if let (Status::Error(e), false) = (&status, quiet) {
            self.unseen_error = Some((e.clone(), at));
            self.unseen_of_level = false;
        }
        if self.lines.len() >= LOG_LIMIT {
            let extra = self.lines.len() + 1 - LOG_LIMIT;
            self.lines.drain(..extra);
        }
        self.lines.push(LogLine {
            status,
            at,
            quiet,
            debug: false,
            notice: false,
            front: self.front,
        });
        self.lines.last_mut().expect("the line just pushed")
    }
}

/// Whether `line` is still the state of what is in front (`front`) at
/// `now` seconds: logged with the same tab in front, and an information
/// line no older than [`STATUS_INFO_SECS`].
fn status_current(line: &LogLine, front: Option<Doc>, now: f64) -> bool {
    line.front == front && (matches!(line.status, Status::Error(_)) || now - line.at <= STATUS_INFO_SECS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_status_bar_shows_only_the_front_documents_current_line() {
        let line = |status, front| LogLine { status, at: 10.0, quiet: false, debug: false, notice: false, front };
        let failed = line(Status::Error("package did not open".into()), None);
        // Still nothing in front: the failure is the state.
        assert!(status_current(&failed, None, 500.0));
        // A package opened since: the old failure is the Console's.
        assert!(!status_current(&failed, Some(Doc::Package), 11.0));
        let said = line(Status::Info("Map Pack opened".into()), Some(Doc::Map));
        assert!(status_current(&said, Some(Doc::Map), 10.0 + STATUS_INFO_SECS));
        assert!(!status_current(&said, Some(Doc::Map), 10.1 + STATUS_INFO_SECS));
    }

    /// The lines since a mark, past the limit and past a repeated error,
    /// which counts and adds no line.
    #[test]
    fn the_lines_since_a_mark_count_a_repeat_and_stop_at_what_is_kept() {
        let mut log = Log::default();
        log.info("before");
        let mark = log.mark();
        assert!(log.since(mark).is_empty());
        log.error("refused");
        log.error_seen();
        let again = log.mark();
        log.error("refused");
        assert_eq!(log.lines().len(), 2);
        assert_eq!(log.since(again)[0].status, Status::Error("refused".into()));
        assert_eq!(log.unseen_error(), Some("refused"), "met again, shown again");
        for i in 0..LOG_LIMIT + 3 {
            log.info(format!("{i}"));
        }
        assert_eq!((log.lines().len(), log.since(mark).len()), (LOG_LIMIT, LOG_LIMIT));
    }

    /// An error nobody touches leaves the footer by itself, and shows again
    /// when it is met again. The Console keeps it all along.
    #[test]
    fn an_error_leaves_the_footer_after_a_while() {
        let mut log = Log::default();
        log.error("refused");
        let at = log.lines()[0].at;
        assert_eq!(log.unseen_error_at(at + STATUS_ERROR_SECS), Some("refused"));
        assert_eq!(log.unseen_error_at(at + STATUS_ERROR_SECS + 0.1), None);
        log.unseen_error = Some(("refused".into(), at - STATUS_ERROR_SECS));
        log.error("refused");
        assert_eq!(log.unseen_error_at(at + STATUS_ERROR_SECS), Some("refused"), "met again");
        assert_eq!(log.lines().len(), 1);
    }

    #[test]
    fn a_notice_of_the_level_is_told_from_what_comes_after_it() {
        let mut log = Log::default();
        log.level_notice("9 flags are left out");
        assert!(log.lines()[0].notice && log.unseen_is_of_level());
        log.info("saved");
        assert!(log.unseen_is_of_level());
        log.error("refused");
        assert!(!log.unseen_is_of_level());
    }

    #[test]
    fn a_line_keeps_the_tab_that_was_in_front_and_its_kind() {
        let mut log = Log { front: Some(Doc::Map), ..Log::default() };
        log.notice("not kept");
        log.front = Some(Doc::Package);
        log.log_debug("detail");
        let [first, second] = log.lines() else { panic!("two lines") };
        assert!(first.notice && !first.quiet && first.front == Some(Doc::Map));
        assert!(second.debug && second.quiet && second.front == Some(Doc::Package));
        assert_eq!(log.status_for(Some(Doc::Map)), Some(&Status::Error("not kept".into())));
        assert_eq!(log.status_for(Some(Doc::Package)), None);
        log.info("Forge mode on: x");
        log.quieten("Forge mode on");
        assert_eq!(log.status(), Some(&Status::Error("not kept".into())));
    }
}
