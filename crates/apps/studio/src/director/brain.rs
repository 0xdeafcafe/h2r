//! The brain behind one decision: an [`Ask`] in, one checked [`Answer`]
//! or a [`BrainError`] out. [`Scripted`] answers from a list, for tests
//! and for a run that needs no network.

use std::collections::VecDeque;

use super::actions::Reply;
use super::obs::Obs;
use super::plan::RoomPlan;

/// The Keychain service of the key the model call reads at send time.
pub const KEY_SERVICE: &str = "anthropic";

/// What a brain is asked.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub obs: Obs,
    pub plan: RoomPlan,
    /// "cadence", "death", "wave", "idle", "pace", "rule:<n>", "manual".
    pub trigger: String,
}

/// What a brain answers with, and what it cost.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub reply: Reply,
    pub model: Option<String>,
    pub latency_ms: u32,
    pub tokens_in: u32,
    pub tokens_out: u32,
    pub cache_read: u32,
    pub cache_write: u32,
    pub usd: f32,
}

impl Answer {
    /// A free answer with no model.
    pub fn free(reply: Reply) -> Self {
        Answer {
            reply,
            model: None,
            latency_ms: 0,
            tokens_in: 0,
            tokens_out: 0,
            cache_read: 0,
            cache_write: 0,
            usd: 0.0,
        }
    }
}

/// Why a brain gave no answer. Never holds a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BrainError {
    Timeout,
    Refusal,
    NoKey,
    OverCap,
    Http(u16),
    BadReply(String),
}

impl BrainError {
    /// The `FallbackRow::why` word.
    pub fn why(&self) -> String {
        match self {
            BrainError::Timeout => "timeout".into(),
            BrainError::Refusal => "refusal".into(),
            BrainError::NoKey => "no_key".into(),
            BrainError::OverCap => "over_cap".into(),
            BrainError::Http(s) => format!("http {s}"),
            BrainError::BadReply(_) => "bad_reply".into(),
        }
    }
}

pub trait Brain: Send {
    fn decide(&mut self, ask: &Ask) -> Result<Answer, BrainError>;
}

/// A brain that answers from a list, oldest first; an empty list is a
/// timeout.
#[derive(Default)]
pub struct Scripted {
    answers: VecDeque<Result<Answer, BrainError>>,
}

impl Scripted {
    pub fn new(answers: impl IntoIterator<Item = Result<Answer, BrainError>>) -> Self {
        Scripted {
            answers: answers.into_iter().collect(),
        }
    }
}

impl Brain for Scripted {
    fn decide(&mut self, _ask: &Ask) -> Result<Answer, BrainError> {
        self.answers.pop_front().unwrap_or(Err(BrainError::Timeout))
    }
}
