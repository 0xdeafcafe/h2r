//! The open script in a running game while it is written
//! (docs/apps/studio/design/game-types.md, "In the game"): which text the
//! game has, when what is typed goes in without a save, an option's slider
//! going in at once, and the line each handler left off at.
//!
//! A text that does not build is never sent, and one the game refused is not
//! sent again until it changes.

use std::time::{Duration, Instant, SystemTime};

use agent_proto::rules::{ReloadMode, Reloaded};
use rules::caps::TICKS_PER_SECOND;

use super::{ReloadState, RulesEditor, outline, reload_params};

/// How long the typing rests before the text goes in.
pub const TYPE_AFTER: Duration = Duration::from_millis(700);
/// How long a line stays lit after it ran, in the game's ticks.
const LIT: u32 = 10 * TICKS_PER_SECOND as u32;

#[derive(Clone, Debug, Default)]
pub struct Live {
    /// What is typed goes in after a pause, without a save.
    pub as_typed: bool,
    /// The text on its way, and the one the game has.
    sending: Option<String>,
    running: Option<String>,
    /// The last text sent, taken or refused.
    tried: Option<String>,
    /// What an option's slider makes of the running text.
    slid: Option<String>,
    /// The text typed last, and since when it has stood.
    rests: Option<(String, Instant)>,
    /// What changed between the last two texts the game took.
    what: String,
    /// When a text last started the match again, and why.
    pub restarted: Option<(SystemTime, String)>,
    /// The line of each op of a text's handlers.
    lines: Option<(String, Option<Vec<Vec<u32>>>)>,
}

/// A line of the script that ran a short while ago.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lit {
    /// 0-based.
    pub line: usize,
    /// Seconds since.
    pub ago: u32,
}

impl Lit {
    pub fn words(self) -> String {
        match self.ago {
            0 => "Ran just now".to_owned(),
            n => format!("Ran {n} s ago"),
        }
    }
}

/// What the parts of a script that differ are called: "on tick", "on tick
/// and home", "4 parts". Empty for the same script.
fn changed(old: &str, new: &str) -> String {
    let parts = |text: &str| -> Vec<(String, String)> {
        let items = outline::items(text);
        let own = |i: usize, s: &outline::Item| i != 0 || !s.detail.starts_with("rules, version");
        let top = items.iter().enumerate().filter(|(i, s)| own(*i, s)).map(|(_, s)| s.depth).min().unwrap_or(0);
        let of = |s: &outline::Item| (s.name.clone(), text.get(s.range.0..s.range.1).unwrap_or_default().to_owned());
        items.iter().enumerate().filter(|(i, s)| own(*i, s) && s.depth == top).map(|(_, s)| of(s)).collect()
    };
    let (old, new) = (parts(old), parts(new));
    let mut names: Vec<&str> = Vec::new();
    for (name, _) in new.iter().filter(|p| !old.contains(p)).chain(old.iter().filter(|p| !new.contains(p))) {
        if !names.contains(&name.as_str()) {
            names.push(name);
        }
    }
    match names.as_slice() {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [one, two] => format!("{one} and {two}"),
        more => format!("{} parts", more.len()),
    }
}

/// Why the match started again, in a few words.
fn restart_words(old: Option<&str>, new: &str, reasons: &[String]) -> String {
    let Some(old) = old else { return "the script went in".to_owned() };
    let Some(first) = reasons.first() else { return "you asked for it".to_owned() };
    let options = |text: &str| rules::compile(text).map_or(0, |ir| ir.options.len());
    match (options(old), options(new)) {
        (old, new) if new > old => "a new option".to_owned(),
        (old, new) if new < old => "an option was taken out".to_owned(),
        _ => first.clone(),
    }
}

/// Both build, and the second keeps the first's options, variables and the
/// rest of what a match holds.
fn in_place(old: &str, new: &str) -> bool {
    match (rules::compile(old), rules::compile(new)) {
        (Ok(old), Ok(new)) => rules::reload::compatible(&old, &new).is_ok(),
        _ => false,
    }
}

impl Live {
    /// Nothing sent yet, and the person's choice of when it goes in kept.
    pub fn afresh(&self) -> Self {
        Self { as_typed: self.as_typed, ..Self::default() }
    }

    /// `text` was sent.
    pub fn sent(&mut self, text: &str) {
        self.sending = Some(text.to_owned());
        self.tried = self.sending.clone();
        self.rests = None;
    }

    /// Takes the game's answer to the last text sent.
    fn heard(&mut self, reload: &ReloadState) {
        match reload {
            ReloadState::Done(done) => {
                if let Some(text) = self.sending.take() {
                    if done.mode == Reloaded::Restarted {
                        self.restarted = Some((SystemTime::now(), restart_words(self.running.as_deref(), &text, &done.reasons)));
                    }
                    self.what = self.running.as_deref().map(|was| changed(was, &text)).unwrap_or_default();
                    self.running = Some(text);
                }
            }
            ReloadState::Refused(_) => self.sending = None,
            ReloadState::Idle | ReloadState::Sending(_) => {}
        }
    }

    /// The game has the script open here, or an earlier text of it.
    pub fn runs(&self) -> bool {
        self.running.is_some()
    }

    /// An option's slider moved it from `before` to `after`. The game's
    /// text takes the option alone, whatever else was typed since.
    pub(super) fn slide(&mut self, name: &str, value: i32) {
        if let Some(base) = self.slid.as_ref().or(self.sending.as_ref()).or(self.running.as_ref())
            && let Ok(text) = rules::form::set_default(base, name, value)
        {
            self.slid = Some(text);
        }
    }

    /// An option's step was taken back or made again.
    pub(super) fn stepped(&mut self, before: &str, after: &str) {
        let base = self.slid.as_deref().or(self.sending.as_deref()).or(self.running.as_deref());
        if base == Some(before) && in_place(before, after) {
            self.slid = Some(after.to_owned());
        }
    }
}

impl RulesEditor {
    /// Once a frame while a game is on the line: what goes in now, if
    /// anything. One text is out at a time.
    pub fn go_live(&mut self, now: Instant) {
        self.live.heard(&self.reload);
        if matches!(self.reload, ReloadState::Sending(_)) || self.outbox.is_some() {
            return;
        }
        if let Some(text) = self.live.slid.take()
            && self.live.runs()
            && self.live.tried.as_ref() != Some(&text)
        {
            // A slider never ends the match: a script that cannot take it in
            // place says why.
            let _ = self.queue_text(Some(&text), ReloadMode::InPlace);
            return;
        }
        if !self.live.as_typed || !self.live.runs() || self.live.tried.as_ref() == Some(&self.text) {
            self.live.rests = None;
            return;
        }
        match &self.live.rests {
            Some((text, since)) if *text == self.text => {
                if now.saturating_duration_since(*since) < TYPE_AFTER {
                    return;
                }
            }
            _ => {
                self.live.rests = Some((self.text.clone(), now));
                return;
            }
        }
        // It rests, and waits for the text to build.
        if reload_params(&self.text, self.mode).is_ok() {
            let _ = self.queue_text(None, self.mode);
        }
    }

    /// The game left the line.
    pub fn game_gone(&mut self) {
        self.said.gone();
        self.match_watch.gone();
        if !matches!(self.reload, ReloadState::Sending(_)) {
            self.live = Live { as_typed: self.live.as_typed, ..Live::default() };
        }
    }

    /// A save sends the text, unless the game has that very text already.
    pub fn save_sends(&self) -> bool {
        self.reload_on_save && !(self.live.running.as_ref() == Some(&self.text) && self.mode != ReloadMode::Restart)
    }

    /// The last update, in a few words and why.
    pub fn went_words(&self) -> Option<(String, String)> {
        let ReloadState::Done(r) = &self.reload else { return None };
        Some(match r.mode {
            Reloaded::InPlace => {
                let what = if self.live.what.is_empty() { "The scores and the players are as they were".to_owned() } else { format!("Only {} changed", self.live.what) };
                ("Updated in place".to_owned(), what)
            }
            Reloaded::Restarted => {
                let why = r.reasons.join(", ");
                let why = if why.is_empty() { "You asked for a restart".to_owned() } else { why };
                ("The match started again".to_owned(), why)
            }
        })
    }

    /// Why what is typed is not in the game yet, while it should go in.
    pub fn waits(&self) -> Option<&'static str> {
        let differs = self.live.runs() && self.live.running.as_ref() != Some(&self.text);
        if !differs || matches!(self.reload, ReloadState::Sending(_)) {
            return None;
        }
        let builds = self.analysis.check.as_ref().is_none_or(|c| c.ok);
        Some(match (self.live.as_typed, builds) {
            (true, false) => "What you are typing goes in when it builds",
            (true, true) if self.live.tried.as_ref() == Some(&self.text) => return None,
            (true, true) => "What you typed goes in when you pause",
            (false, _) => "The game has the script as it was last put in",
        })
    }

    /// The lines the game's handlers left off at in the last ten seconds,
    /// in line order. None unless the game runs the very text open here.
    pub fn lit(&mut self) -> Vec<Lit> {
        let Some(said) = self.said.state() else { return Vec::new() };
        let here = self.analysis.check.as_ref().and_then(|c| c.hash.as_ref());
        let Some(budget) = &said.budget else { return Vec::new() };
        if said.ran.is_empty() || said.hash.as_ref() != here || self.analysed.as_deref() != Some(self.text.as_str()) {
            return Vec::new();
        }
        if self.live.lines.as_ref().is_none_or(|(of, _)| *of != self.text) {
            self.live.lines = Some((self.text.clone(), rules::lang::lines(&self.text)));
        }
        let Some((_, Some(lines))) = &self.live.lines else { return Vec::new() };
        let mut out: Vec<Lit> = Vec::new();
        for ran in &said.ran {
            let since = budget.tick.saturating_sub(ran.tick);
            let line = lines.get(usize::from(ran.handler)).and_then(|ops| ops.get(usize::from(ran.op)));
            let Some(line) = line.and_then(|l| (*l as usize).checked_sub(1)).filter(|_| since <= LIT) else { continue };
            let lit = Lit { line, ago: since / TICKS_PER_SECOND as u32 };
            match out.iter_mut().find(|l| l.line == line) {
                Some(l) => l.ago = l.ago.min(lit.ago),
                None => out.push(lit),
            }
        }
        out.sort_by_key(|l| l.line);
        out
    }
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;
