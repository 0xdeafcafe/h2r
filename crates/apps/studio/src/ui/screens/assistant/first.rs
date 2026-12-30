//! A conversation nothing was said in: a question, and three things to ask
//! about what is open (docs/apps/studio/assistant.md, "Before anything is
//! said"). While nothing else wants Guilty Spark it is his question, and the
//! page keeps a place for him over it. He is never drawn here: he is the one
//! on the window (`ui::spark`), who comes over.
//!
//! With nobody to answer it is who could, each alike.

use spark_guide::lines;

use crate::app::App;
use crate::assistant::connect::{Standing, install_url};
use crate::assistant::conversation::{Choice, Way};
use crate::assistant::labels::{self, Open};
use crate::assistant::ollama;
use crate::ui::kit::button::{self, Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::layout::{Area, Pad, Stick};
use crate::ui::kit::motion::{RISE, Ways, ease};
use crate::ui::kit::spark::VISITS;
use crate::ui::kit::talk::{self, states};
use crate::ui::kit::tokens::space;
use crate::ui::shell::Cx;

use super::Assistant;
use super::said::ROUND;

/// Beside all of it, where the panel has the room.
const SIDES: (f32, f32) = (13.0, 41.0);
/// The width the words want before the sides have any.
const WANTS: f32 = 290.0;
/// His place, and the room under it, under the words, and over each thing to
/// ask.
const PLACE: f32 = VISITS + 4.0;
const UNDER_HIM: f32 = 10.0;
const UNDER_WORDS: f32 = 10.0;
const APART: f32 = 4.0;
/// Over "Who should answer?".
const OVER_WHO: f32 = 30.0;
/// The least height that holds him with the rest.
const LEAST: f32 = 320.0;
/// When the words are there, in seconds after the page came, and how long
/// they take. With him they wait until he is nearly there.
const WORDS: [f32; 2] = [0.7, 0.4];
const THINGS: [f32; 2] = [1.1, 0.35];
const EACH: f32 = 0.09;

#[derive(Default)]
pub(super) struct First {
    /// Seconds since it came in sight, and the frame it was last drawn in.
    since: f32,
    frame: usize,
    ways: Ways,
    /// How tall all of it was.
    tall: f32,
}

/// How far something is that comes `at` seconds after the page.
fn seen(since: f32, [at, takes]: [f32; 2], still: bool) -> f32 {
    if still { 1.0 } else { ease((since - at) / takes) }
}

/// The room beside it in a panel `width` wide.
fn sides(width: f32) -> f32 {
    ((width - WANTS) * 0.5).clamp(SIDES.0, SIDES.1).floor()
}

/// Those who can answer, in the order they are shown.
const WHO: [Choice; 5] = [Choice::ALL[1], Choice::ALL[0], Choice::OLLAMA, Choice::ALL[2], Choice::ALL[3]];

/// The one thing that gets somebody ready to answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gets {
    Use,
    SignIn,
    Get,
    Download,
    Stop,
    Look,
    /// It is looked for.
    Nothing,
}

impl Gets {
    /// The words of its button, and what that does.
    fn words(self) -> (&'static str, &'static str) {
        match self {
            Self::Use | Self::Nothing => ("Use it", "It answers from now on. You can change that at any time"),
            Self::SignIn => ("Sign in", "Opens the program's own sign-in. ick sees no password and no key"),
            Self::Get => ("Get it", "Opens the page it comes from in your browser"),
            Self::Download => ("Download", "Ollama downloads the model to your computer and keeps it"),
            Self::Stop => ("Stop", "Ends the download. What is here already is not downloaded again"),
            Self::Look => ("Look again", "Asks again whether it runs. Open Ollama first"),
        }
    }
}

/// How `choice` stands in plain words, and what gets it ready. `coming` is how
/// far its download is.
fn stands(choice: Choice, standing: &Standing, coming: Option<f32>) -> (String, Gets) {
    let ollama = choice.way == Way::Ollama;
    if let Some(share) = coming {
        return (format!("Downloading a model, {} %", (share * 100.0) as u32), Gets::Stop);
    }
    match standing {
        Standing::Ready(how) => ((*how).to_owned(), Gets::Use),
        Standing::Looking => ("Looking for it".to_owned(), Gets::Nothing),
        Standing::Missing if ollama => ("Runs on this computer, no account".to_owned(), Gets::Get),
        Standing::Missing => ("Not on this computer".to_owned(), Gets::Get),
        Standing::SignedOut => ("Here, signed out".to_owned(), Gets::SignIn),
        Standing::Asleep => ("Here, not running".to_owned(), Gets::Look),
        Standing::NoModel => (format!("Here, needs a model of {}", ollama::size(App::assistant_offer().1)), Gets::Download),
    }
}

impl Assistant {
    /// Whether nothing is said yet and the one who is to answer cannot: the
    /// page is who can, and there is no box to type in.
    pub(super) fn nobody(&self, cx: &mut Cx<'_, '_>, id: Option<&str>) -> bool {
        let empty = match id {
            Some(id) => cx.app.assistant.get(id).is_some_and(|c| c.entries.is_empty()) && !self.asks.any(cx.app, id),
            None => !self.finds.on() && !cx.app.assistant.loading() && super::none_listed(cx.app),
        };
        empty && cx.app.assistant.draft.is_empty() && !self.answers_soon(cx, id)
    }

    /// The one who is to answer can, or is looked for.
    fn answers_soon(&self, cx: &mut Cx<'_, '_>, id: Option<&str>) -> bool {
        let choice = match id.and_then(|id| cx.app.assistant.get(id)) {
            Some(c) => c.choice,
            None => cx.app.assistant.settings().choice,
        };
        matches!(cx.app.assistant_standing(choice), Standing::Ready(_) | Standing::Looking)
    }

    /// Conversation `id`, or the list, with nothing in it yet.
    pub(super) fn nothing_yet(&mut self, cx: &mut Cx<'_, '_>, id: Option<&str>, room: Area) {
        if self.answers_soon(cx, id) {
            self.first_things(cx, id.is_none(), room);
        } else {
            self.who_answers(cx, room);
        }
    }

    /// All who could answer, each alike: how it stands, and the one thing that
    /// gets it ready.
    fn who_answers(&mut self, cx: &mut Cx<'_, '_>, room: Area) {
        let ui = cx.ui;
        let mut does = None;
        room.scroll(ui, "##assistant-nobody", |column| {
            column.inset(ROUND, |body| {
                body.space(OVER_WHO);
                body.put(|width| talk::welcome(ui, "Who should answer?", "", 1.0, width));
                body.gap(APART);
                body.put(|width| {
                    let use_it = Button::new("assistant-by-guide", "Use it", "Guilty Spark answers from the guide. Nothing leaves this computer");
                    if states::who(ui, "Guilty Spark's guide", "Finds it in the guide and shows you", &use_it, width) {
                        does = Some((None, Gets::Use));
                    }
                });
                for choice in WHO {
                    let standing = cx.app.assistant_standing(choice);
                    // Rush is for who has it already.
                    if choice.way == Way::Rush && !standing.ready() {
                        continue;
                    }
                    let coming = cx.app.assistant.links.pull.as_ref().filter(|p| choice.way == Way::Ollama && p.failed.is_none()).map(|p| p.share());
                    let (stands, gets) = stands(choice, &standing, coming);
                    let key = format!("assistant-by-{}", choice.id());
                    let (words, tip) = gets.words();
                    let button = Button::new(&key, words, tip).off((gets == Gets::Nothing).then_some("ick is looking for it"));
                    if body.put(|width| states::who(ui, choice.label(), &stands, &button, width)) {
                        does = Some((Some(choice), gets));
                    }
                }
                if !self.wrong.is_empty() {
                    body.put(|width| feedback::explain(ui, Level::Error, &self.wrong, width));
                }
            });
        });
        let Some((choice, gets)) = does else { return };
        self.wrong.clear();
        let Some(choice) = choice else { return cx.app.spark_uses_guide() };
        let went = match gets {
            Gets::Use => cx.app.pick_default_assistant(choice),
            Gets::SignIn => {
                cx.app.assistant.links.awaited = Some(choice);
                cx.app.pick_default_assistant(choice).and_then(|()| cx.app.assistant_sign_in(choice))
            }
            Gets::Get => {
                cx.app.assistant.links.awaited = Some(choice);
                button::open_web(ui, install_url(choice));
                Ok(())
            }
            Gets::Download => cx.app.pick_default_assistant(choice).and_then(|()| cx.app.assistant_download()),
            Gets::Stop => {
                cx.app.assistant.links.pull = None;
                Ok(())
            }
            Gets::Look => {
                cx.app.assistant.links.look_again();
                Ok(())
            }
            Gets::Nothing => Ok(()),
        };
        self.wrong = went.err().unwrap_or_default();
    }

    fn first_things(&mut self, cx: &mut Cx<'_, '_>, list: bool, room: Area) {
        let ui = cx.ui;
        let still = crate::theme::motion::reduced();
        let first = &mut self.first;
        let frame = ui.frame_count();
        if first.frame + 1 < frame {
            // It was away: it comes anew.
            *first = First { tall: first.tall, ..First::default() };
        }
        (first.frame, first.since) = (frame, first.since + ui.io().delta_time().min(0.1));
        let (open, things) = labels::first_things(&cx.app.assistant_labels());
        // Once somebody writes he is off, and so is what could be asked first.
        let open_box = cx.app.assistant.draft.is_empty();
        let comes = cx.app.spark.may_visit && room.height() >= LEAST;
        let [asks, says] = match open {
            _ if !comes => [lines::FIRST_ALONE, ""],
            Open::Level => lines::FIRST_LEVEL,
            Open::Tag => lines::FIRST_TAG,
            Open::Nothing => lines::FIRST_NOTHING,
        };
        let early = if comes { 0.0 } else { WORDS[0] };
        let since = first.since + early;
        if !still && since < THINGS[0] + THINGS[1] + 3.0 * EACH {
            crate::perf::keep_drawing("assistant");
        }
        let him = ease(first.ways.turn(ui, "him", comes, RISE));
        let left = ease(first.ways.turn(ui, "all", open_box, RISE));
        if left <= 0.0 {
            return;
        }
        let mut picked = None;
        let mut his = false;
        room.scroll(ui, "##assistant-first", |column| {
            let was = self.first.tall;
            column.space(((room.height() - was) * 0.5).max(0.0).floor());
            let width = column.width();
            let tall = column.inset(Pad::sides(sides(width), 0.0), |body| {
                let place = body.band(PLACE * him, |area| area.stick(Stick::Centre, [PLACE.min(area.width()), PLACE * him]));
                if let Some(place) = place.filter(|_| open_box && comes && him >= 1.0) {
                    let ([l, t], [r, b]) = place.corners();
                    cx.app.spark.visits = Some([l, t, r, b]);
                    talk::his_place(place);
                }
                body.space(UNDER_HIM * him);
                let from = body.put(|width| {
                    let from = Area::here(ui, [width, 0.0]).corners().0[1];
                    talk::welcome(ui, asks, says, left * seen(since, WORDS, still), width);
                    from
                });
                body.space(UNDER_WORDS);
                for (n, thing) in things.iter().enumerate() {
                    body.space(APART);
                    let seen = left * seen(since - n as f32 * EACH, THINGS, still);
                    if body.put(|width| talk::suggestion(ui, &format!("assistant-first-{n}"), thing, seen, width)) {
                        picked = Some(n);
                    }
                }
                let chats = cx.app.assistant.list.iter().filter(|c| c.spark && !c.said_nothing()).count();
                if list && chats > 0 {
                    body.space(space::WORD);
                    let words = format!("Show Guilty Spark's chats, {chats}");
                    body.put(|_| his = Button::new("assistant-spark", &words, super::HIS).tone(Tone::Link).show(ui));
                }
                let foot = body.put(|width| Area::here(ui, [width, 0.0]).corners().0[1]);
                foot - from + (PLACE + UNDER_HIM) * him
            });
            if (tall - was).abs() > 0.5 {
                self.first.tall = tall;
                crate::perf::keep_drawing("assistant");
            }
        });
        if let Some(n) = picked {
            cx.app.assistant.draft.text.clone_from(&things[n]);
            self.say.take();
        }
        if his {
            self.list_his(cx.app, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::connect::SIGNED_IN;

    #[test]
    fn each_who_could_answer_has_one_thing_that_gets_it_ready() {
        let of = |choice, standing: Standing| stands(choice, &standing, None);
        assert_eq!(of(WHO[0], Standing::Missing), ("Not on this computer".into(), Gets::Get));
        assert_eq!(of(WHO[1], Standing::SignedOut), ("Here, signed out".into(), Gets::SignIn));
        assert_eq!(of(WHO[1], Standing::Ready(SIGNED_IN)).1, Gets::Use);
        assert_eq!(of(Choice::OLLAMA, Standing::Missing), ("Runs on this computer, no account".into(), Gets::Get));
        assert_eq!(of(Choice::OLLAMA, Standing::NoModel).1, Gets::Download);
        assert_eq!(stands(Choice::OLLAMA, &Standing::NoModel, Some(0.355)), ("Downloading a model, 35 %".into(), Gets::Stop));
        assert_eq!(WHO.map(Choice::label), ["Codex", "Claude", "Ollama", "Claude through Rush", "Codex through Rush"]);
    }

    #[test]
    fn the_words_come_one_after_another_and_at_once_with_no_movement() {
        assert_eq!(seen(0.0, WORDS, false), 0.0);
        assert_eq!(seen(1.1, WORDS, false), 1.0);
        assert!(seen(1.3, THINGS, false) > seen(1.3 - EACH, THINGS, false));
        assert_eq!(seen(0.0, THINGS, true), 1.0);
    }

    #[test]
    fn the_sides_are_as_drawn_and_yield_in_a_narrow_panel() {
        assert_eq!(sides(396.0), 41.0);
        assert_eq!(sides(280.0), 13.0);
        assert_eq!(sides(600.0), 41.0);
    }
}
