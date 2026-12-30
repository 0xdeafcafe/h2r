//! A level script put into the running level while it is written
//! (docs/apps/studio/design/scripts.md, "While the level runs"): what is
//! sent to the game's `hs.swap`, when it goes by itself, and what came of
//! it. The level is loaded again only when the person asks for that.
//!
//! A text that does not compile here is never sent.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use agent_proto::RpcError;
use agent_proto::hs::{Named, SwapParams, SwapResult, SwapThreads};
use hs::Options;

use super::script_edit::Refusal;
use super::scripts::nav;

/// How long the typing rests before the text goes in.
pub const TYPE_AFTER: Duration = Duration::from_millis(700);

/// When a changed script goes into the running level by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum When {
    /// Only when it is asked for.
    Asked,
    #[default]
    OnSave,
    AsTyped,
}

impl When {
    pub const ALL: [Self; 3] = [Self::Asked, Self::OnSave, Self::AsTyped];

    pub fn id(self) -> &'static str {
        match self {
            Self::Asked => "asked",
            Self::OnSave => "on_save",
            Self::AsTyped => "as_typed",
        }
    }
}

/// How the last one went.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Went {
    #[default]
    Idle,
    Sending,
    Done(SwapResult),
    /// Why it did not go in. The level can be loaded again with it.
    Refused(String),
}

#[derive(Debug, Default)]
pub struct Swap {
    pub when: When,
    /// What a script that is running does with its new text.
    pub threads: SwapThreads,
    pub went: Went,
    /// Waiting for the game link (`play` takes it).
    pub outbox: Option<SwapParams>,
    /// The last text sent of each definition.
    tried: BTreeMap<nav::Key, String>,
    /// The definition on its way, and the texts the game took.
    sent: Option<(nav::Key, String)>,
    taken: BTreeMap<nav::Key, String>,
    /// The text typed last, and since when it has stood.
    rests: Option<(nav::Key, String, Instant)>,
    /// The text that rests does not compile.
    pub waits: bool,
}

impl Swap {
    /// The game left the line, or loaded the level again: it has the
    /// level's own scripts.
    pub fn level_loads(&mut self) {
        self.tried.clear();
        self.taken.clear();
        (self.rests, self.waits) = (None, false);
        if self.went != Went::Sending {
            self.went = Went::Idle;
        }
    }

    /// The game's answer.
    pub fn answered(&mut self, result: Result<serde_json::Value, RpcError>) {
        self.went = match result {
            Ok(v) => match serde_json::from_value(v) {
                Ok(r) => {
                    self.taken.extend(self.sent.take());
                    Went::Done(r)
                }
                Err(e) => Went::Refused(format!("the game's answer did not read: {e}")),
            },
            Err(e) => Went::Refused(e.message),
        };
    }

    /// The text of `key` the running game has, when it is not the level's.
    pub fn text_of(&self, key: &nav::Key) -> Option<&str> {
        self.taken.get(key).map(String::as_str)
    }

    /// One line: what the last one did, or why it did not.
    pub fn line(&self) -> Option<String> {
        match &self.went {
            Went::Idle => None,
            Went::Sending => Some("Going into the running level".to_owned()),
            Went::Done(r) => Some(r.line()),
            Went::Refused(why) => Some(format!("Not put in: {why}")),
        }
    }
}

/// The words of a source, as a builtin's name would stand in it.
fn words(source: &str) -> BTreeSet<&str> {
    source.split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '"' | ';')).filter(|w| !w.is_empty()).collect()
}

impl super::App {
    /// What puts `source` in the running level: the text, with what the
    /// names in it are worth here. Refused when it does not compile.
    pub fn script_swap_params(&mut self, source: &str) -> Result<SwapParams, Refusal> {
        self.sync_scripts();
        let l = self.scripts_loaded().map_err(Refusal::Refused)?;
        let level = self.session.scenario();
        let names: RefCell<Vec<Named>> = RefCell::default();
        let resolve = |_: u16, ty: &str, token: &[u8]| {
            let name = std::str::from_utf8(token).ok()?;
            let value = level?.script_value(ty, name)?;
            let named = Named { ty: ty.to_owned(), name: name.to_owned(), value };
            let mut names = names.borrow_mut();
            if !names.contains(&named) {
                names.push(named);
            }
            Some(value)
        };
        let options = Options { naming: Some(&l.naming), resolve: Some(&resolve), ..Options::default() };
        hs::compile(&l.tables, &l.catalog, source, &options).map_err(Refusal::Problems)?;
        let said = words(source);
        let builtins = (0..l.catalog.functions().len())
            .filter_map(|i| {
                let name = l.naming.name(i).filter(|n| said.contains(n))?;
                Some((u16::try_from(i).ok()?, name.to_owned()))
            })
            .collect();
        Ok(SwapParams {
            source: source.to_owned(),
            threads: self.scripts.swap.threads,
            names: names.into_inner(),
            builtins,
            ..SwapParams::default()
        })
    }

    /// Queues `source` for the running level.
    pub fn script_swap(&mut self, source: &str) -> Result<(), Refusal> {
        self.can_apply_script_to_test().map_err(|why| Refusal::Refused(why.to_owned()))?;
        let params = self.script_swap_params(source)?;
        if let Some((key, _)) = self.script_shown() {
            self.scripts.swap.tried.insert(key.clone(), source.to_owned());
            self.scripts.swap.sent = Some((key, source.to_owned()));
        }
        let swap = &mut self.scripts.swap;
        (swap.outbox, swap.went, swap.rests) = (Some(params), Went::Sending, None);
        Ok(())
    }

    /// The definition being edited and its text.
    pub fn script_shown(&self) -> Option<(nav::Key, String)> {
        let l = self.scripts_loaded().ok()?;
        let key = nav::Key::of(&l.map, l.entry(self.scripts.selected?)?);
        let text = self.scripts.drafts.borrow().get(&key)?.text.clone();
        Some((key, text))
    }

    /// Whether the script of `key` has a thread of its own to start.
    pub fn script_starts(&self, key: &nav::Key) -> Result<(), &'static str> {
        if key.global {
            return Err("A global holds a value. Only a script runs");
        }
        let l = self.scripts_loaded().map_err(|_| "Pick a script first")?;
        let kind = l.entries.iter().find(|e| nav::Key::of(&l.map, e) == *key).map(|e| e.kind.as_str());
        match kind {
            Some("static" | "stub") => Err("It runs when another script calls it. Run one that does"),
            Some("command_script") => Err("It runs when a script gives it to an actor with cs_run_command_script"),
            _ => Ok(()),
        }
    }

    /// **Run this script**: the script shown starts from its top in the
    /// running level, as it is typed, whether or not it has finished.
    pub fn script_run(&mut self) -> Result<(), Refusal> {
        let (key, text) = self.script_shown().ok_or_else(|| Refusal::Refused("Pick a script first".to_owned()))?;
        self.script_starts(&key).map_err(|why| Refusal::Refused(why.to_owned()))?;
        self.script_swap(&text)?;
        if let Some(params) = &mut self.scripts.swap.outbox {
            params.threads = SwapThreads::StartAgain;
            params.run_finished = true;
        }
        Ok(())
    }

    /// `source` was saved to the level: it goes into the running one too.
    pub(super) fn script_saved(&mut self, source: &str) {
        if self.scripts.swap.when == When::Asked || self.can_apply_script_to_test().is_err() {
            return;
        }
        if let Err(why) = self.script_swap(source) {
            self.scripts.swap.went = Went::Refused(why.line());
        }
    }

    /// Once a frame while the level's own test is on the line: what is typed
    /// goes in after a pause, when it compiles.
    pub fn scripts_go_live(&mut self, now: Instant) {
        let busy = self.scripts.swap.went == Went::Sending;
        if self.scripts.swap.when != When::AsTyped || busy || self.can_apply_script_to_test().is_err() {
            return;
        }
        let Some((key, text)) = self.script_shown() else { return };
        let base = self.scripts.drafts.borrow().get(&key).map(|d| d.base.clone());
        let swap = &mut self.scripts.swap;
        if swap.tried.get(&key).or(base.as_ref()) == Some(&text) {
            (swap.rests, swap.waits) = (None, false);
            return;
        }
        match &swap.rests {
            Some((of, was, since)) if *of == key && *was == text => {
                if swap.waits || now.saturating_duration_since(*since) < TYPE_AFTER {
                    return;
                }
            }
            _ => {
                (swap.rests, swap.waits) = (Some((key, text, now)), false);
                return;
            }
        }
        // It is not compiled again until it changes.
        if self.script_swap(&text).is_err() {
            self.scripts.swap.waits = true;
        }
    }
}

#[cfg(test)]
#[path = "script_swap_tests.rs"]
mod tests;
