//! What waits for the owner at the end of a conversation: a yes, an answer,
//! a sign-in, or a message that did not go
//! (docs/apps/studio/assistant.md, "The panel").

use std::collections::{HashMap, HashSet};

use crate::app::App;
use crate::assistant::wire::{Answer, Ask, Question, Wants, clip};
use crate::ui::kit::button::{self, Button, Tone};
use crate::ui::kit::field::TextField;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Pad};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::talk;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::shell::Cx;

use super::said::TITLE_UNDER;

/// The longest a request is when it is shown.
const SHOWN: usize = 6000;

/// What is picked and typed for one question so far.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Picked {
    on: Vec<usize>,
    typed: String,
}

impl Picked {
    fn pick(&mut self, n: usize, several: bool) {
        match self.on.iter().position(|on| *on == n) {
            Some(at) if several => {
                self.on.remove(at);
            }
            Some(_) => {}
            None if several => self.on.push(n),
            None => {
                self.on = vec![n];
                self.typed.clear();
            }
        }
    }

    /// The answer, empty while there is none.
    fn answer(&self, q: &Question) -> Vec<String> {
        let typed = self.typed.trim();
        let picked = q.choices.iter().enumerate().filter(|(n, _)| self.on.contains(n)).map(|(_, (name, _))| name.clone());
        // What is typed takes the place of a single pick.
        let picked: Vec<String> = if typed.is_empty() || q.several { picked.collect() } else { Vec::new() };
        picked.into_iter().chain((!typed.is_empty()).then(|| typed.to_owned())).collect()
    }
}

#[derive(Default)]
pub(super) struct Asks {
    /// By the question's ask and its own id.
    picked: HashMap<(String, String), Picked>,
    /// The asks whose request is folded open.
    shown: HashSet<String>,
}

impl Asks {
    /// Whether something of conversation `id` waits for the owner.
    pub(super) fn any(&self, app: &App, id: &str) -> bool {
        app.assistant.talk(id).is_some_and(|t| t.signed_out.is_some() || t.held || !t.asks.is_empty())
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, id: &str, width: f32) -> Result<(), String> {
        let ui = cx.ui;
        let Some(talk) = cx.app.assistant.talk(id) else { return Ok(()) };
        let asks: Vec<_> = talk.asks.iter().map(|o| o.ask.clone()).collect();
        let (held, signed_out) = (talk.held, talk.signed_out.clone());
        self.picked.retain(|(ask, _), _| asks.iter().any(|a| a.id == *ask));
        self.shown.retain(|ask| asks.iter().any(|a| a.id == *ask));
        layout::column_wide(ui, width, |column| {
            column.gap(space::WORD);
            let mut said = None;
            for ask in &asks {
                if let Some(answer) = column.put(|width| self.ask(cx, ask, width)) {
                    said = Some((ask.id.clone(), answer));
                }
            }
            if let Some((ask, answer)) = said {
                cx.app.assistant_answer(id, &ask, &answer)?;
            }
            if signed_out.is_some() || held {
                return column.put(|width| self.stuck(cx, id, signed_out, width));
            }
            Ok(())
        })
    }

    fn ask(&mut self, cx: &mut Cx<'_, '_>, ask: &Ask, width: f32) -> Option<Answer> {
        let ui = cx.ui;
        let mut answer = None;
        talk::card(ui, width, t::GOLD, |width| match &ask.wants {
            Wants::Leave { what, detail, always } => answer = self.leave(cx, &ask.id, what, detail.trim(), *always, width),
            Wants::Answers(all) => answer = self.questions(cx, &ask.id, all, width),
        });
        answer
    }

    /// Whether it may do something. A sentence of why is read, a command is
    /// shown as it is, and a request as it goes over the wire on a press.
    fn leave(&mut self, cx: &mut Cx<'_, '_>, ask: &str, what: &str, detail: &str, always: bool, width: f32) -> Option<Answer> {
        let ui = cx.ui;
        let keys = ["yes", "no", "always", "shows"].map(|k| format!("assistant-{k}-{ask}"));
        let (question, yes) = asked(what);
        let shows = self.shown.contains(ask);
        talk::asks(ui, &question, width);
        let detail_is = Detail::of(detail);
        layout::column_wide(ui, width, |column| {
            column.space(space::ICON);
            match detail_is {
                Detail::Words => column.put(|width| talk::says(ui, detail, t::DIM, width)),
                Detail::Command | Detail::Request if detail_is == Detail::Command || shows => {
                    let name = if detail_is == Detail::Command { "What it would do" } else { "The request" };
                    if column.put(|width| talk::raw(ui, &format!("assistant-ask-{ask}"), name, &clip(detail, SHOWN), width)) {
                        crate::ui::interact::set_system_text(ui, detail);
                    }
                }
                _ => {}
            }
            column.space(TITLE_UNDER);
            let left = [
                Button::new(&keys[0], &yes, "Lets it do this once").tone(Tone::Primary),
                Button::new(&keys[1], "Not now", "Keeps it from this. It goes on without"),
            ];
            let mut right = Vec::new();
            if detail_is == Detail::Request {
                let words = if shows { "Hide the request" } else { "The request" };
                right.push((Button::new(&keys[3], words, "Shows exactly what it would do").tone(Tone::Link), None));
            }
            if always {
                let does = "Lets it do this, and the like of it, for the rest of this conversation";
                right.push((Button::new(&keys[2], "Always allow", does).tone(Tone::Link), Some(Answer::Always)));
            }
            let (right, said): (Vec<_>, Vec<_>) = right.into_iter().unzip();
            match column.put(|width| talk::actions(ui, width, None, &left, &right))? {
                0 => Some(Answer::Yes),
                1 => Some(Answer::No),
                n => {
                    let said = said.into_iter().nth(n - left.len()).flatten();
                    if said.is_none() && !self.shown.remove(ask) {
                        self.shown.insert(ask.to_owned());
                    }
                    said
                }
            }
        })
    }

    fn questions(&mut self, cx: &mut Cx<'_, '_>, ask: &str, all: &[Question], w: f32) -> Option<Answer> {
        let ui = cx.ui;
        layout::column_wide(ui, w, |column| {
            for (n, q) in all.iter().enumerate() {
                let picked = self.picked.entry((ask.to_owned(), q.id.clone())).or_default();
                if q.head.is_empty() {
                    column.put(|width| talk::asks(ui, &q.text, width));
                } else {
                    column.put(|width| talk::asks(ui, &q.head, width));
                    column.put(|width| talk::says(ui, &q.text, t::DIM, width));
                }
                for (c, (name, means)) in q.choices.iter().enumerate() {
                    let key = format!("assistant-pick-{ask}-{n}-{c}");
                    let tip = Tip::new(name, if means.is_empty() { "Picks this answer" } else { means });
                    let mut on = picked.on.contains(&c);
                    let hit = column.put(|_| match q.several {
                        true => button::check(ui, &key, &tip, &mut on, false, None),
                        false => button::radio(ui, &key, &tip, on, false, None),
                    });
                    if hit {
                        picked.pick(c, q.several);
                    }
                    if !means.is_empty() {
                        column.inset(Pad { left: size::CHECK + space::WORD, ..Pad::default() }, |body| {
                            body.put(|width| talk::says(ui, means, t::DIM, width));
                        });
                    }
                }
                let hint = if q.choices.is_empty() { "Your answer" } else { "Something else" };
                let key = format!("assistant-typed-{ask}-{n}");
                column.put(|width| TextField::new(&key, Tip::new(hint, "An answer in your own words"), hint, width).show(ui, &mut picked.typed));
            }
            let told: Vec<(String, Vec<String>)> =
                all.iter().map(|q| (q.id.clone(), self.picked.get(&(ask.to_owned(), q.id.clone())).map(|p| p.answer(q)).unwrap_or_default())).collect();
            let off = told.iter().any(|(_, a)| a.is_empty()).then_some("Answer every question first");
            let of = |name: &str| format!("assistant-{name}-{ask}");
            let keys = [of("tell"), of("skip")];
            let left = [
                Button::new(&keys[0], "Answer", "Sends the answers").tone(Tone::Primary).off(off),
                Button::new(&keys[1], "Skip", "Leaves them unanswered. It goes on without"),
            ];
            column.put(|width| talk::actions(ui, width, None, &left, &[])).map(|n| if n == 0 { Answer::Told(told) } else { Answer::No })
        })
    }

    /// A message did not go: who has to sign in, and Try again.
    fn stuck(&self, cx: &mut Cx<'_, '_>, id: &str, signed_out: Option<String>, width: f32) -> Result<(), String> {
        let ui = cx.ui;
        let choice = cx.app.assistant.get(id).map(|c| c.choice).unwrap_or_default();
        let keyed = cx.app.assistant.settings().keyed(choice);
        let mut went = Ok(());
        talk::card(ui, width, t::WARN, |w| {
            let words = match &signed_out {
                Some(why) if why.trim().is_empty() => format!("{} is not signed in", choice.label()),
                Some(why) => why.clone(),
                None => "Your last message was not sent".to_owned(),
            };
            talk::asks(ui, &words, w);
            let sign_in = Button::new("assistant-sign-in", "Sign in", "Opens the program's own sign-in in the Terminal. ick sees no password and no key").icon(Icon::Key);
            let again = Button::new("assistant-again", "Try again", "Sends your message again").tone(Tone::Primary);
            let other = Button::new("assistant-other", "Connections\u{2026}", "Shows who else can answer here").tone(Tone::Link);
            // A key that does not work is not mended by a sign-in.
            let left = if signed_out.is_some() && !keyed { vec![again, sign_in] } else { vec![again] };
            layout::column_wide(ui, w, |column| {
                column.space(TITLE_UNDER);
                let hit = column.put(|width| talk::actions(ui, width, None, &left, &[other]));
                match hit {
                    Some(0) => cx.app.assistant_go_on(id),
                    Some(n) if n < left.len() => went = cx.app.assistant_sign_in(choice),
                    Some(_) => cx.app.assistant.connect = true,
                    None => {}
                }
            });
        });
        went
    }
}

/// What is told of something it asks leave for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Detail {
    None,
    /// A sentence of why.
    Words,
    /// A command, a file, an address: it is what would happen.
    Command,
    /// What a tool is given, as JSON.
    Request,
}

impl Detail {
    fn of(detail: &str) -> Self {
        if detail.is_empty() {
            Self::None
        } else if detail.starts_with(['{', '[']) || detail.contains("\n{") {
            Self::Request
        } else if detail.ends_with(['.', '?', '!']) && !detail.contains('\n') && detail.starts_with(char::is_uppercase) {
            Self::Words
        } else {
            Self::Command
        }
    }
}

/// What it asks leave for as a question, and what the button for a yes says:
/// what it would do in one word, where the question begins with it.
fn asked(what: &str) -> (String, String) {
    const DOES: [&str; 12] = ["Start", "Run", "Open", "Read", "Write", "Change", "Save", "Delete", "Search", "Make", "Play", "Use"];
    let what = what.trim();
    let yes = what.split_whitespace().next().filter(|w| DOES.contains(w)).unwrap_or("Allow");
    let question = if what.ends_with(['?', '.', '!']) { what.to_owned() } else { format!("{what}?") };
    (question, yes.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn question(several: bool) -> Question {
        let choices = ["Red", "Blue"].map(|c| (c.to_owned(), String::new())).to_vec();
        Question { id: "q".into(), choices, several, ..Question::default() }
    }

    #[test]
    fn one_answer_is_picked_or_typed_and_not_both() {
        let q = question(false);
        let mut p = Picked::default();
        assert!(p.answer(&q).is_empty());
        p.pick(0, false);
        p.pick(1, false);
        assert_eq!(p.answer(&q), ["Blue"]);
        p.typed = " Green ".into();
        assert_eq!(p.answer(&q), ["Green"]);
        p.pick(0, false);
        assert_eq!((p.answer(&q), p.typed.as_str()), (vec!["Red".to_owned()], ""));
    }

    #[test]
    fn several_are_ticked_and_typed_together() {
        let q = question(true);
        let mut p = Picked::default();
        p.pick(1, true);
        p.pick(0, true);
        p.typed = "Green".into();
        assert_eq!(p.answer(&q), ["Red", "Blue", "Green"]);
        p.pick(1, true);
        assert_eq!(p.answer(&q), ["Red", "Green"]);
    }

    #[test]
    fn a_yes_says_what_it_is_a_yes_to() {
        let of = |what| asked(what);
        assert_eq!(of("Start a game with four bots?"), ("Start a game with four bots?".into(), "Start".into()));
        assert_eq!(of("Run a command"), ("Run a command?".into(), "Run".into()));
        assert_eq!(of("Go outside its folder").1, "Allow");
    }

    #[test]
    fn a_request_is_shown_on_a_press_and_a_command_at_once() {
        assert_eq!(Detail::of(""), Detail::None);
        assert_eq!(Detail::of("It plays coagulation with your draft."), Detail::Words);
        assert_eq!(Detail::of("rm -rf build"), Detail::Command);
        assert_eq!(Detail::of("ls\nto look."), Detail::Command);
        assert_eq!(Detail::of("{\"a\": 1}"), Detail::Request);
        assert_eq!(Detail::of("Run add?\n{\"a\":1}"), Detail::Request);
    }
}
