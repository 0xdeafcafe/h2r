//! How a conversation goes on after an answer that did not come or was
//! stopped ([`super::broke`]), and what is done with an answer that is there:
//! asked for again, or taken back (docs/apps/studio/assistant.md, "When an
//! answer does not come").

use std::time::Instant;

use super::broke::{Again, Broke, Sends, SignIn};
use super::connect::Standing;
use super::conversation::{Choice, Entry};
use super::wire::{Answer, Wants};
use super::{App, Talk, again, gone};
use crate::app::dates;

impl Talk {
    /// What the program said when it needed a sign-in.
    pub(crate) fn signed_out(&self) -> Option<&str> {
        match &self.broke {
            Some(Broke::SignedOut { said, .. }) => Some(said),
            _ => None,
        }
    }

    /// The person has to do something before it goes on.
    pub(crate) fn needs_owner(&self) -> bool {
        !self.asks.is_empty() || self.broke.as_ref().is_some_and(|b| !b.by_itself())
    }

    /// The connection went once more: the next try, while there is one.
    pub(super) fn lost(&mut self, why: String) {
        self.tries = self.tries.saturating_add(1);
        self.broke = Some(Broke::Lost { why, again: Again::after(self.tries) });
    }
}

impl App {
    /// Goes on with what broke off or waits (Try again, Go on): the last
    /// message once more when nothing answered it, else the rest of its answer.
    /// After a stop with something waiting, that goes.
    pub fn assistant_go_on(&mut self, id: &str) {
        let Some(c) = self.assistant.list.iter_mut().find(|c| c.id == id) else { return };
        let talk = self.assistant.talks.entry(id.to_owned()).or_default();
        if talk.working() {
            return;
        }
        let broke = talk.broke.take();
        if matches!(broke, Some(Broke::Lost { again: None, .. })) {
            // The person asks for it: the count starts again.
            talk.tries = 0;
        }
        if (broke.is_some() || talk.queue.is_empty())
            && let Some(message) = c.resumption()
        {
            talk.queue.insert(0, message);
        }
        talk.held = false;
        self.assistant_go(id);
    }

    /// Has `choice` go on with it, which the person pressed for.
    pub fn assistant_go_on_with(&mut self, id: &str, choice: Choice) -> Result<(), String> {
        let model = self.assistant.settings().models.get(choice.id()).cloned();
        self.assistant_choose(id, choice, model)?;
        self.assistant_go_on(id);
        Ok(())
    }

    /// The first other one that is connected and has something left of its plan.
    pub(crate) fn assistant_another(&mut self, id: &str) -> Option<Choice> {
        let now = self.assistant.get(id)?.choice;
        let mut others = Choice::ALL.into_iter().filter(|c| *c != now);
        others.find(|c| self.assistant_standing(*c).ready() && self.assistant_usage(*c).used_up().is_none())
    }

    /// The lost connection is not tried again by itself.
    pub fn assistant_stop_trying(&mut self, id: &str) {
        if let Some(Broke::Lost { again, .. }) = self.assistant.talks.get_mut(id).and_then(|t| t.broke.as_mut()) {
            *again = None;
        }
    }

    /// When the plan of conversation `id` is back, as far as it is known.
    pub(crate) fn assistant_back(&mut self, id: &str) -> Option<u64> {
        if let Some(Broke::UsedUp { sends: Some(sends), .. }) = self.assistant.talk(id).and_then(|t| t.broke.as_ref()) {
            return Some(sends.at);
        }
        let choice = self.assistant.get(id)?.choice;
        self.assistant_usage(choice).used_up()?.resets
    }

    /// The message goes by itself once the plan is back, or no longer does.
    pub fn assistant_send_when_back(&mut self, id: &str, on: bool) {
        let at = self.assistant_back(id).filter(|_| on);
        if let Some(Broke::UsedUp { sends, .. }) = self.assistant.talks.get_mut(id).and_then(|t| t.broke.as_mut()) {
            *sends = at.map(Sends::when);
        }
    }

    /// Opens the sign-in of the program of conversation `id`. Its message goes
    /// once that is done.
    pub fn assistant_sign_in_for(&mut self, id: &str) -> Result<(), String> {
        let choice = self.assistant.get(id).ok_or_else(|| gone(id))?.choice;
        let out = self.assistant_standing(choice) == Standing::SignedOut;
        self.assistant_sign_in(choice)?;
        self.assistant.links.awaited = Some(choice);
        if let Some(Broke::SignedOut { opened, .. }) = self.assistant.talks.get_mut(id).and_then(|t| t.broke.as_mut()) {
            *opened = Some(SignIn::began(out));
        }
        Ok(())
    }

    /// Goes on with every conversation whose reason to stand still is over.
    pub(super) fn assistant_goes_on(&mut self) {
        let (now, clock) = (Instant::now(), dates::now());
        let still = self.assistant.talks.iter().filter(|(_, t)| !t.working() && t.broke.as_ref().is_some_and(Broke::by_itself));
        let ids: Vec<String> = still.map(|(id, _)| id.clone()).collect();
        for id in ids {
            let Some(choice) = self.assistant.get(&id).map(|c| c.choice) else { continue };
            // The look at a sign-in is the only one that asks anybody.
            let signs_in = self.assistant.talk(&id).is_some_and(|t| t.signed_out().is_some());
            let standing = if signs_in { self.assistant_standing(choice) } else { Standing::Looking };
            let Some(broke) = self.assistant.talks.get_mut(&id).and_then(|t| t.broke.as_mut()) else { continue };
            let due = match broke {
                Broke::SignedOut { opened: Some(opened), .. } => opened.is_done(standing == Standing::SignedOut, standing.ready(), now),
                broke => broke.is_due(now, clock),
            };
            if !due {
                continue;
            }
            if signs_in && self.assistant.links.awaited == Some(choice) {
                self.assistant.links.awaited = None;
            }
            self.assistant_go_on(&id);
        }
    }

    /// Asks message `at` once more, at the end. Nothing said since is lost.
    pub fn assistant_ask_again(&mut self, id: &str, at: usize) -> Result<(), String> {
        let c = self.assistant.get(id).ok_or_else(|| gone(id))?;
        let Some(Entry::You { message, .. }) = c.entries.get(at) else { return Err("That is not a message of yours".to_owned()) };
        let mut message = again(message.clone());
        message.about.extend(self.assistant_goes_along());
        self.assistant_send(id, message)
    }

    /// Why the changes of the answer to message `at` cannot be taken back.
    pub(crate) fn assistant_keeps(&self, id: &str, at: usize) -> Option<&'static str> {
        let changes = self.assistant.get(id).map(|c| c.changes(at)).unwrap_or_default();
        if changes.is_empty() {
            return Some("This answer changed nothing");
        }
        let left = || changes.iter().map(|m| m.change).filter(|c| !c.undone);
        if left().next().is_none() {
            return Some("It is taken back already");
        }
        let Some(newest) = left().filter_map(|c| c.step).max() else {
            return Some("ick was closed since: use Undo on the page where it was made");
        };
        if self.can_take_back(newest) {
            return None;
        }
        Some(if self.undo_took(newest) { "Undo took it back already" } else { "Newer changes sit on top: undo those first" })
    }

    /// Takes back all that the answer to message `at` changed, the newest first.
    pub fn assistant_take_back(&mut self, id: &str, at: usize) -> Result<(), String> {
        if let Some(why) = self.assistant_keeps(id, at) {
            return Err(why.to_owned());
        }
        let changes = self.assistant.get(id).map(|c| c.changes(at)).unwrap_or_default();
        let mut steps: Vec<(u64, String)> =
            changes.iter().filter(|m| !m.change.undone).filter_map(|m| Some((m.change.step?, m.used.to_owned()))).collect();
        steps.sort_by_key(|(step, _)| std::cmp::Reverse(*step));
        for (_, used) in steps {
            self.assistant_undo(id, &used)?;
        }
        Ok(())
    }
}

impl App {
    /// What is typed in the box answers the question that waits, in the
    /// person's own words. None when no question waits, or nothing is typed.
    pub(crate) fn assistant_answer_in_words(&mut self, id: &str) -> Option<Result<(), String>> {
        let words = self.assistant.draft.text.trim().to_owned();
        let (ask, questions) = self.assistant.talk(id)?.asks.iter().find_map(|o| match &o.ask.wants {
            Wants::Answers(all) => Some((o.ask.id.clone(), all.iter().map(|q| q.id.clone()).collect::<Vec<_>>())),
            Wants::Leave { .. } => None,
        })?;
        if words.is_empty() {
            return None;
        }
        let told = questions.into_iter().map(|q| (q, vec![words.clone()])).collect();
        let went = self.assistant_answer(id, &ask, &Answer::Told(told));
        if went.is_ok() {
            self.assistant.draft.text.clear();
        }
        Some(went)
    }
}
