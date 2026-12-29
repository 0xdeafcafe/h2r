//! A call never leaves the question about unsaved changes behind
//! (docs/apps/studio/agent-api/agent-api.md, "Unsaved changes"): one that
//! would open another level is refused before it does anything, and one that
//! asked all the same is answered with the question's own words, the question
//! taken back. The person's own question, there before the call, stays.

use serde_json::Value;
use studio_proto::{code, method as m};

use super::{Reply, RpcError, err, shell_press, tour_state};
use crate::app::{Action, Answer, App};

/// How to go on for a call that takes `discard`.
pub(super) const OR_DISCARD: &str = "pass \"discard\": true to lose them";
/// How to go on for one that does not.
pub(super) const OR_CLOSE: &str = "close the level without them (doc.close {\"doc\":\"map\",\"discard\":true})";

/// The name of a level that is not there yet, for [`over_unsaved`].
pub(super) const A_NEW_LEVEL: &str = "";

/// Refuses a call that opens the made map `name` over changes that are not
/// saved, naming them and `or`, the other way on beside saving.
pub(super) fn over_unsaved(app: &App, name: &str, or: &str) -> Result<(), RpcError> {
    let unsaved = app.unsaved_before(&Action::OpenPackageEntry(name.to_owned()));
    if unsaved.is_empty() {
        return Ok(());
    }
    Err(err(code::UNSAVED, format!("Not saved: {}. Save first (doc.save), or {or}, then ask again", unsaved.join(", "))))
}

/// The calls whose question stays: a restart is the person's to answer
/// (`held` of its answer says it waits), a tour's stand-in is the picture, and
/// a press is what a person's would be, question and all.
pub(super) fn may_ask(method: &str) -> bool {
    method == m::STUDIO_RESTART || method == tour_state::METHOD || method == shell_press::METHOD.name
}

/// `reply`, or why it did not go on when the call left a question.
pub(super) fn answered(app: &mut App, reply: Reply) -> Reply {
    // A restart asked for through another method (`command.run`) is a restart.
    if matches!(app.pending(), None | Some(Action::RestartStudio)) {
        return reply;
    }
    let asks = app.unsaved_asks();
    app.resolve(Answer::Cancel);
    let Some(asks) = asks.filter(|_| reply.is_ok()) else {
        return reply;
    };
    let mut e = err(
        code::UNSAVED,
        format!("Not saved: {}. What comes after that was not done. Save first (doc.save), or {OR_CLOSE}, then ask again", asks.unsaved.join(", ")),
    );
    // What the call did before it had to ask is done, and stands.
    e.data = Some(serde_json::json!({"unsaved": asks.unsaved, "done": reply.unwrap_or(Value::Null)}));
    Err(e)
}

#[cfg(test)]
#[path = "leaving_tests.rs"]
mod tests;
