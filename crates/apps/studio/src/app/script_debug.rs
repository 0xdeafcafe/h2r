//! Stops in a level's scripts, and stepping past them
//! (docs/apps/studio/design/scripts.md, "While the level runs"): where the
//! stops are in the text being typed, what the game was last told of them,
//! and the steps waiting to go to it (`hs.stops`, `hs.step`).

use std::collections::{BTreeMap, VecDeque};

use agent_proto::hs::{StepHow, StepParams, StopAt, StopsParams, StopsResult};

use super::App;
use super::scripts::nav;

/// What the game is asked next.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Stops(StopsParams),
    Step(StepParams),
}

/// The stops of one script: each a byte of `text`, the name of a call.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Stops {
    text: String,
    at: Vec<usize>,
}

#[derive(Debug, Default)]
pub struct Debug {
    stops: BTreeMap<nav::Key, Stops>,
    /// The stops the game was last told of. None since it loaded.
    told: Option<StopsParams>,
    pub outbox: VecDeque<Ask>,
    /// Why a stop is not one in the game: its script, its token and the
    /// reason.
    refused: Vec<(String, u32, String)>,
    /// What the watch list asks: globals and calls, as they were typed.
    pub watch: Vec<String>,
}

impl Debug {
    /// The game left the line or loaded the level again: it has no stops.
    pub fn level_loads(&mut self) {
        self.told = None;
        self.outbox.clear();
        self.refused.clear();
    }

    /// The game's answer to `hs.stops`.
    pub fn stops_answered(&mut self, result: Result<StopsResult, String>) {
        self.refused = match result {
            Ok(r) => r.refused.into_iter().map(|r| (r.script, r.token, r.why)).collect(),
            Err(why) => vec![(String::new(), 0, why)],
        };
    }

    /// Why a stop of `script` is not in the game.
    pub fn refusal(&self, script: &str) -> Option<&str> {
        self.refused.iter().find(|(s, ..)| s.is_empty() || s == script).map(|(.., why)| why.as_str())
    }

    pub fn any(&self) -> bool {
        self.stops.values().any(|s| !s.at.is_empty())
    }

    /// The lines with a stop in `key`, whose text is `text` now.
    pub fn lines(&mut self, key: &nav::Key, text: &str) -> Vec<usize> {
        let Some(stops) = self.stops.get_mut(key) else { return Vec::new() };
        stops.follow(text);
        let mut lines: Vec<usize> = stops.at.iter().map(|at| text[..*at].matches('\n').count()).collect();
        lines.dedup();
        lines
    }
}

impl Stops {
    /// The text changed: every stop the change is not over goes with it.
    fn follow(&mut self, text: &str) {
        if self.text != text {
            let old = std::mem::replace(&mut self.text, text.to_owned());
            self.at = self.at.iter().filter_map(|at| script_steps::moved(&old, text, *at)).collect();
        }
    }
}

impl App {
    /// Sets a stop on `line` (0-based) of the script shown, or takes the one
    /// there off. Says why a line can not have one.
    pub fn script_stop(&mut self, line: usize) -> Result<bool, &'static str> {
        let (key, text) = self.script_shown().ok_or("Pick a script first")?;
        if key.global {
            return Err("A global has no lines that run");
        }
        let (at, _) = script_steps::call_on_line(&text, line).ok_or("Nothing starts on this line. Put the stop on a line with a call")?;
        let stops = self.scripts.debug.stops.entry(key).or_default();
        stops.follow(&text);
        let had = stops.at.contains(&at);
        if had {
            stops.at.retain(|a| *a != at);
        } else {
            stops.at.push(at);
            stops.at.sort_unstable();
        }
        Ok(!had)
    }

    /// The stops as the running game counts them. A script the game has in
    /// another text has them where that text has the same call.
    fn script_stops(&self) -> StopsParams {
        let Ok(l) = self.scripts_loaded() else { return StopsParams::default() };
        let mut stops = Vec::new();
        for (key, own) in self.scripts.debug.stops.iter().filter(|(k, s)| k.map == l.map && !s.at.is_empty()) {
            let base = l.entries.iter().find(|e| nav::Key::of(&l.map, e) == *key).map(|e| e.source.source.as_str());
            let Some(runs) = self.scripts.swap.text_of(key).or(base) else { continue };
            for at in &own.at {
                if let Some(token) = script_steps::moved(&own.text, runs, *at).and_then(|at| script_steps::token_at(runs, at)) {
                    stops.push(StopAt { script: key.name.clone(), token });
                }
            }
        }
        StopsParams { stops }
    }

    /// Once a frame while the level's own test is on the line: tells the game
    /// of stops it has not heard of.
    pub fn script_stops_go(&mut self) {
        if self.can_apply_script_to_test().is_err() || self.scripts.swap.went == super::script_swap::Went::Sending {
            return;
        }
        let now = self.script_stops();
        let debug = &mut self.scripts.debug;
        let same = debug.told.as_ref().map_or(now.stops.is_empty(), |told| *told == now);
        if !same {
            debug.told = Some(now.clone());
            debug.outbox.push_back(Ask::Stops(now));
        }
    }

    /// The running script was replaced: the game counts its calls afresh.
    pub fn script_stops_again(&mut self) {
        self.scripts.debug.told = None;
    }

    /// Whether a script is held, so that it can be let go or stepped.
    pub fn can_step_script(&self) -> Result<(), &'static str> {
        self.can_apply_script_to_test().map_err(|_| "Play the level first")?;
        if self.scripts.live.threads.iter().any(|t| t.held) {
            Ok(())
        } else {
            Err("No script is held. Press left of a line number to stop the game there")
        }
    }

    /// Lets a held script go on, or one step further.
    pub fn script_step_held(&mut self, how: StepHow) -> Result<(), &'static str> {
        self.can_step_script()?;
        // The one shown goes first when several are held.
        let shown = self.script_shown().map(|(key, _)| key.name);
        let held = || self.scripts.live.threads.iter().filter(|t| t.held);
        let one = held().find(|t| Some(&t.name) == shown.as_ref()).or_else(|| held().next());
        let thread = one.and_then(|t| u32::try_from(t.slot).ok()).filter(|_| how != StepHow::On);
        self.scripts.debug.outbox.push_back(Ask::Step(StepParams { how, thread }));
        for t in &mut self.scripts.live.threads {
            t.held = false;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "script_debug_tests.rs"]
mod tests;
