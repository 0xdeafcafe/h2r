//! The seam between the loop and a model: the loop pushes text to a
//! [`Brain`] and polls what happened; the model's calls arrive by the
//! director socket (`director.act`), never as a return value here.
//! [`Scripted`] runs a closure on each push, for tests and for a run that
//! needs no account.

use std::collections::VecDeque;

pub mod rush;
pub mod text;
#[cfg(test)]
mod tests;

/// What a push carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PushKind {
    /// A fresh observation.
    Obs,
    /// A death or a new wave, into a turn under way.
    Event,
    /// A new round's plan.
    Plan,
}

/// One message to the brain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Push {
    pub id: u32,
    pub tick: u64,
    pub kind: PushKind,
    pub text: String,
}

/// What a brain reports back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BrainEvent {
    /// The turn is over; `reply` is the model's last words.
    TurnEnded { reply: String },
    /// The approver let the session's shell command through.
    Approved { text: String },
    /// The approver refused it.
    Denied { text: String },
    /// The session is gone.
    Gone,
}

/// Why a push did not go. Never holds a key; Studio has none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BrainError {
    NoRush,
    OldRush(String),
    SignedOut,
    Send(String),
    Gone,
}

impl BrainError {
    /// The `FallbackRow::why` word.
    pub fn why(&self) -> String {
        match self {
            BrainError::NoRush | BrainError::OldRush(_) | BrainError::SignedOut => {
                "no_account".into()
            }
            BrainError::Send(_) => "send_failed".into(),
            BrainError::Gone => "session_gone".into(),
        }
    }
}

pub trait Brain: Send {
    /// Sends one push; an error is a push that did not go.
    fn push(&mut self, p: &Push) -> Result<(), BrainError>;
    /// What happened since the last poll, oldest first.
    fn poll(&mut self) -> Vec<BrainEvent>;
    /// Stops the turn under way.
    fn interrupt(&mut self);
    /// Ends the session.
    fn stop(&mut self);
}

/// A brain that runs a closure on each push and reports the events it
/// returns at the next poll.
pub struct Scripted {
    on_push: Box<dyn FnMut(&Push) -> Vec<BrainEvent> + Send>,
    events: VecDeque<BrainEvent>,
}

impl Scripted {
    pub fn new(on_push: impl FnMut(&Push) -> Vec<BrainEvent> + Send + 'static) -> Self {
        Scripted {
            on_push: Box::new(on_push),
            events: VecDeque::new(),
        }
    }
}

impl Brain for Scripted {
    fn push(&mut self, p: &Push) -> Result<(), BrainError> {
        let out = (self.on_push)(p);
        self.events.extend(out);
        Ok(())
    }

    fn poll(&mut self) -> Vec<BrainEvent> {
        self.events.drain(..).collect()
    }

    fn interrupt(&mut self) {}

    fn stop(&mut self) {}
}
