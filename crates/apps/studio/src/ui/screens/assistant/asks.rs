//! What waits for the owner at the end of a conversation: a yes, or an
//! answer. A message that did not go has its card in `held.rs`
//! (docs/apps/studio/assistant.md, "The panel").

use std::collections::{HashMap, HashSet};

use dear_imgui_rs::{Key, Ui};

use crate::app::App;
use crate::assistant::wire::{Answer, Ask, Question, Wants, clip};
use crate::ui::interact;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::layout;
use crate::ui::kit::talk;
use crate::ui::kit::talk::states::Choose;
use crate::ui::kit::tokens::{self as t, space};
use crate::ui::shell::Cx;

use super::said::TITLE_UNDER;

/// The longest a request is when it is shown.
const SHOWN: usize = 6000;

/// What is told when the program is to choose for itself.
const YOU_CHOOSE: &str = "You choose";

/// The keys that pick one of a question's answers.
const NUMBERS: [Key; 9] = [Key::Key1, Key::Key2, Key::Key3, Key::Key4, Key::Key5, Key::Key6, Key::Key7, Key::Key8, Key::Key9];

/// The answer whose number is pressed, while nothing is typed in.
fn number(ui: &Ui) -> Option<usize> {
    let io = ui.io();
    if interact::text_active(ui) || io.key_ctrl() || io.key_super() || io.key_alt() || io.key_shift() {
        return None;
    }
    NUMBERS.iter().position(|key| ui.is_key_pressed_with_repeat(*key, false))
}

/// What is picked for one question so far. An answer in the person's own
/// words is typed in the box.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Picked {
    on: Vec<usize>,
}

impl Picked {
    fn pick(&mut self, n: usize, several: bool) {
        match self.on.iter().position(|on| *on == n) {
            Some(at) if several => {
                self.on.remove(at);
            }
            Some(_) => {}
            None if several => self.on.push(n),
            None => self.on = vec![n],
        }
    }

    /// The answer, empty while there is none.
    fn answer(&self, q: &Question) -> Vec<String> {
        q.choices.iter().enumerate().filter(|(n, _)| self.on.contains(n)).map(|(_, (name, _))| name.clone()).collect()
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
        app.assistant.talk(id).is_some_and(|t| !t.asks.is_empty()) || super::held::any(app, id)
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, id: &str, width: f32) -> Result<(), String> {
        let ui = cx.ui;
        let asks: Vec<_> = cx.app.assistant.talk(id).map(|t| t.asks.iter().map(|o| o.ask.clone()).collect()).unwrap_or_default();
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
            if super::held::any(cx.app, id) {
                return column.put(|width| super::held::card(cx, id, width));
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
            match detail_is {
                Detail::Words => {
                    column.space(TITLE_UNDER);
                    column.put(|width| talk::says(ui, detail, t::DIM, width));
                }
                Detail::Command | Detail::Request if detail_is == Detail::Command || shows => {
                    column.space(TITLE_UNDER);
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
        if let Some(c) = number(ui).filter(|_| cx.focused) {
            self.pick_by_number(ask, all, c);
        }
        layout::column_wide(ui, w, |column| {
            column.gap(TITLE_UNDER);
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
                    let one = Choose { id: &key, words: name, means, number: c + 1, of: q.choices.len(), on: picked.on.contains(&c), several: q.several };
                    if column.put(|width| one.show(ui, width)).clicked {
                        picked.pick(c, q.several);
                    }
                }
            }
            let told: Vec<(String, Vec<String>)> =
                all.iter().map(|q| (q.id.clone(), self.picked.get(&(ask.to_owned(), q.id.clone())).map(|p| p.answer(q)).unwrap_or_default())).collect();
            let off = told.iter().any(|(_, a)| a.is_empty()).then_some(if all.len() > 1 {
                "Pick an answer to each, or type yours in the box"
            } else {
                "Pick an answer, or type yours in the box"
            });
            let of = |name: &str| format!("assistant-{name}-{ask}");
            let keys = [of("tell"), of("skip")];
            let left = [
                Button::new(&keys[0], "Answer", "Sends what is picked").tone(Tone::Primary).off(off),
                Button::new(&keys[1], YOU_CHOOSE, "Leaves it to the assistant, which goes on with what it thinks best"),
            ];
            let hit = column.put(|width| talk::actions(ui, width, None, &left, &[]))?;
            Some(if hit == 0 { Answer::Told(told) } else { you_choose(all) })
        })
    }

    /// The key of a number picks that answer of the first question with none,
    /// and of the last once each has one.
    fn pick_by_number(&mut self, ask: &str, all: &[Question], c: usize) {
        let open = |q: &&Question| self.picked.get(&(ask.to_owned(), q.id.clone())).is_none_or(|p| p.on.is_empty());
        let Some(q) = all.iter().find(open).or(all.last()).filter(|q| c < q.choices.len()) else { return };
        self.picked.entry((ask.to_owned(), q.id.clone())).or_default().pick(c, q.several);
    }
}

/// Every question left to the program.
fn you_choose(all: &[Question]) -> Answer {
    Answer::Told(all.iter().map(|q| (q.id.clone(), vec![YOU_CHOOSE.to_owned()])).collect())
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
    fn one_answer_is_picked_at_a_time() {
        let q = question(false);
        let mut p = Picked::default();
        assert!(p.answer(&q).is_empty());
        p.pick(0, false);
        p.pick(1, false);
        assert_eq!(p.answer(&q), ["Blue"]);
        p.pick(0, false);
        assert_eq!(p.answer(&q), ["Red"]);
    }

    #[test]
    fn a_number_picks_in_the_first_question_that_has_no_answer() {
        let mut asks = Asks::default();
        let all = [question(false), Question { id: "r".into(), ..question(false) }];
        let picks = |asks: &Asks| ["q", "r"].map(|q| asks.picked.get(&("a".to_owned(), q.to_owned())).map(|p| p.on.clone()).unwrap_or_default());
        asks.pick_by_number("a", &all, 4);
        assert_eq!(picks(&asks), [vec![], Vec::<usize>::new()], "there is no fifth answer");
        asks.pick_by_number("a", &all, 1);
        asks.pick_by_number("a", &all, 0);
        assert_eq!(picks(&asks), [vec![1], vec![0]]);
        asks.pick_by_number("a", &all, 1);
        assert_eq!(picks(&asks), [vec![1], vec![1]]);
    }

    #[test]
    fn you_choose_answers_every_question() {
        let all = [question(false), Question { id: "r".into(), ..question(true) }];
        let Answer::Told(told) = you_choose(&all) else { panic!("it is an answer") };
        assert_eq!(told.iter().map(|(q, a)| (q.as_str(), a.concat())).collect::<Vec<_>>(), [("q", "You choose".into()), ("r", "You choose".to_owned())]);
    }

    #[test]
    fn several_are_picked_together_in_the_order_they_were_asked() {
        let q = question(true);
        let mut p = Picked::default();
        p.pick(1, true);
        p.pick(0, true);
        assert_eq!(p.answer(&q), ["Red", "Blue"]);
        p.pick(1, true);
        assert_eq!(p.answer(&q), ["Red"]);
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
