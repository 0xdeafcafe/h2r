//! What waits for the owner at the end of a conversation: a yes, an answer,
//! a sign-in, or a message that did not go
//! (docs/apps/studio/assistant.md, "The panel").

use std::collections::HashMap;

use crate::app::App;
use crate::assistant::wire::{Answer, Ask, Question, Wants};
use crate::ui::kit::bar;
use crate::ui::kit::button::{self, Button, Tone};
use crate::ui::kit::field::TextField;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Pad};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::{feedback, markdown, talk, words};
use crate::ui::shell::Cx;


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
}

impl Asks {
    /// Whether conversation `id` has something to show here.
    pub(super) fn any(&self, app: &App, id: &str) -> bool {
        app.assistant.talk(id).is_some_and(|t| t.working() || t.signed_out.is_some() || t.held || !t.asks.is_empty())
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, id: &str, width: f32) -> Result<(), String> {
        let ui = cx.ui;
        let Some(talk) = cx.app.assistant.talk(id) else { return Ok(()) };
        let asks: Vec<_> = talk.asks.iter().map(|o| o.ask.clone()).collect();
        let since = talk.since;
        let (stopping, held, signed_out) = (talk.stopping, talk.held, talk.signed_out.clone());
        self.picked.retain(|(ask, _), _| asks.iter().any(|a| a.id == *ask));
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
            if let Some(since) = since.filter(|_| asks.is_empty()) {
                let words = if stopping { "Stopping".to_owned() } else { format!("Working, {}", lasted(since.elapsed().as_secs())) };
                column.put(|width| words::paragraph(ui, &words, t::DIM, width));
                column.gap(0.0);
                column.put(|width| feedback::progress(ui, width, None));
                crate::perf::keep_drawing("assistant");
            }
            Ok(())
        })
    }

    fn ask(&mut self, cx: &mut Cx<'_, '_>, ask: &Ask, width: f32) -> Option<Answer> {
        let ui = cx.ui;
        let mut answer = None;
        talk::card(ui, width, t::GOLD, |width| match &ask.wants {
            Wants::Leave { what, detail, always } => {
                words::paragraph(ui, what, t::TEXT, width);
                if !detail.trim().is_empty() {
                    markdown::code(ui, &format!("assistant-ask-{}", ask.id), "It would", detail, width);
                }
                bar::action_group_spaced(ui, space::icon(), |row| {
                    let of = |name: &str| format!("assistant-{name}-{}", ask.id);
                    if row.show(Button::new(&of("yes"), "Allow", "Lets it do this once").tone(Tone::Primary)) {
                        answer = Some(Answer::Yes);
                    }
                    let does = "Lets it do this, and the like of it, for the rest of this conversation";
                    if *always && row.show(Button::new(&of("always"), "Always here", does)) {
                        answer = Some(Answer::Always);
                    }
                    if row.show(Button::new(&of("no"), "No", "Keeps it from this. It goes on without")) {
                        answer = Some(Answer::No);
                    }
                });
            }
            Wants::Answers(all) => answer = self.questions(cx, &ask.id, all, width),
        });
        answer
    }

    fn questions(&mut self, cx: &mut Cx<'_, '_>, ask: &str, all: &[Question], w: f32) -> Option<Answer> {
        let ui = cx.ui;
        layout::column_wide(ui, w, |column| {
            for (n, q) in all.iter().enumerate() {
                let picked = self.picked.entry((ask.to_owned(), q.id.clone())).or_default();
                if !q.head.is_empty() {
                    column.put(|width| words::paragraph(ui, &q.head, t::DIM, width));
                }
                column.put(|width| words::paragraph(ui, &q.text, t::TEXT, width));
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
                            body.put(|width| words::paragraph(ui, means, t::DIM, width));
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
            column.put(|_| bar::action_group_spaced(ui, space::icon(), |row| {
                let of = |name: &str| format!("assistant-{name}-{ask}");
                if row.show(Button::new(&of("tell"), "Answer", "Sends the answers").tone(Tone::Primary).off(off)) {
                    return Some(Answer::Told(told));
                }
                row.show(Button::new(&of("skip"), "Skip", "Leaves them unanswered. It goes on without")).then_some(Answer::No)
            }))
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
            words::paragraph(ui, &words, t::TEXT, w);
            bar::action_group_spaced(ui, space::icon(), |row| {
                // A key that does not work is not mended by a sign-in.
                if signed_out.is_some() && !keyed {
                    let does = "Opens the program's own sign-in in the Terminal. ick sees no password and no key";
                    if row.show(Button::new("assistant-sign-in", "Sign in", does).icon(Icon::Key)) {
                        went = cx.app.assistant_sign_in(choice);
                    }
                }
                if row.show(Button::new("assistant-again", "Try again", "Sends your message again").tone(Tone::Primary)) {
                    cx.app.assistant_go_on(id);
                }
                if row.show(Button::new("assistant-other", "Connections\u{2026}", "Shows who else can answer here")) {
                    cx.app.assistant.connect = true;
                }
            });
        });
        went
    }
}

/// "12 s", "3 min".
fn lasted(s: u64) -> String {
    match s {
        0..60 => format!("{s} s"),
        _ => format!("{} min", s / 60),
    }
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
    fn a_wait_is_said_in_seconds_and_then_minutes() {
        assert_eq!([lasted(9), lasted(59), lasted(130)], ["9 s", "59 s", "2 min"]);
    }
}
