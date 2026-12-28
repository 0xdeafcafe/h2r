//! What the paired game reported about this level's scripts. The two
//! read-only requests can answer at different game ticks. Neither identifies
//! a byte of the editor's source, or says that an absent thread has finished.

use std::collections::BTreeMap;

use super::script_sample::Sampler;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Thread {
    pub name: String,
    pub kind: String,
    pub wake: i64,
    pub slot: u64,
    /// The call it is at, when it is in one.
    pub at: Option<At>,
    /// A stop holds it there.
    pub held: bool,
}

/// Where a thread is: atom `token` of the body of script `within`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct At {
    pub token: u32,
    pub within: String,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Global {
    pub name: String,
    pub ty: String,
    pub value: String,
}

impl Live {
    /// What `call` last answered, in a few words. An argument that is itself
    /// a call matches any value.
    pub fn answer(&self, call: &script_steps::Call) -> Option<String> {
        let same = |args: &[String]| {
            args.len() == call.args.len() && args.iter().zip(&call.args).all(|(a, b)| b == "*" || a.eq_ignore_ascii_case(b))
        };
        let (_, value) = self.answers.iter().find(|((name, args), _)| *name == call.name && same(args))?;
        Some(script_steps::answer_words(&call.name, value))
    }

    /// The threads in `script`, or in it as a static script another calls.
    pub fn in_script<'a>(&'a self, script: &'a str) -> impl Iterator<Item = &'a Thread> {
        self.threads.iter().filter(move |t| t.name == script || t.at.as_ref().is_some_and(|at| at.within == script))
    }
}

#[derive(Default)]
pub(crate) struct Live {
    pub threads: Vec<Thread>,
    pub globals: Vec<Global>,
    pub tick: Option<u64>,
    pub globals_tick: Option<u64>,
    /// What each call last answered, by its name and its arguments as the
    /// game says them.
    pub answers: BTreeMap<(String, Vec<String>), String>,
    pub stale: bool,
    pub pending: bool,
    /// Freeze just this reading. Does not pause or otherwise change the game.
    pub held: bool,
    pub note: &'static str,
    /// Technical details for a tooltip only.
    pub detail: Option<String>,
    pub(super) sampler: Sampler,
}
