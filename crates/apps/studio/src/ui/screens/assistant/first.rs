//! A conversation nothing was said in: a question, and three things to ask
//! about what is open (docs/apps/studio/assistant.md, "Before anything is
//! said"). While nothing else wants Guilty Spark it is his question, and the
//! page keeps a place for him over it. He is never drawn here: he is the one
//! on the window (`ui::spark`), who comes over.

use spark_guide::lines;

use crate::assistant::connect::Standing;
use crate::assistant::labels::{self, Open};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Pad, Stick};
use crate::ui::kit::motion::{RISE, Ways, ease};
use crate::ui::kit::spark::VISITS;
use crate::ui::kit::talk;
use crate::ui::kit::tokens::space;
use crate::ui::shell::Cx;

use super::Assistant;

/// Beside all of it, where the panel has the room.
const SIDES: (f32, f32) = (13.0, 41.0);
/// The width the words want before the sides have any.
const WANTS: f32 = 290.0;
/// His place, and the room under it, under the words, and over each thing to
/// ask.
const PLACE: f32 = VISITS + 2.0;
const UNDER_HIM: f32 = 14.0;
const UNDER_WORDS: f32 = 18.0;
const APART: f32 = 4.0;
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

impl Assistant {
    /// Conversation `id`, or the list, with nothing in it yet.
    pub(super) fn nothing_yet(&mut self, cx: &mut Cx<'_, '_>, id: Option<&str>, room: Area) {
        let choice = match id.and_then(|id| cx.app.assistant.get(id)) {
            Some(c) => c.choice,
            None => cx.app.assistant.settings().choice,
        };
        let who = choice.label();
        let (words, does) = match cx.app.assistant_standing(choice) {
            Standing::Ready(_) | Standing::Looking => return self.first_things(cx, id.is_none(), room),
            Standing::Missing => (format!("{who} is not on this computer"), "Shows who can answer here, and how to get them"),
            Standing::SignedOut => (format!("{who} is not signed in"), "Shows who can answer here, and how to sign in"),
            Standing::Asleep => (format!("{who} is not running. Open it, and it can answer"), "Shows how each of them stands"),
            Standing::NoModel => (format!("{who} has no model that can answer"), "Shows the model it can download"),
        };
        if feedback::empty(cx.ui, "assistant-first", Icon::Chat, &words, "", Some(("Connections\u{2026}", does)), room.size()) {
            cx.app.assistant.connect = true;
        }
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
        // He is off as soon as somebody writes.
        let comes = cx.app.spark.may_visit && cx.app.assistant.draft.is_empty() && room.height() >= LEAST;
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
        let mut picked = None;
        let mut his = false;
        room.scroll(ui, "##assistant-first", |column| {
            let was = self.first.tall;
            column.space(((room.height() - was) * 0.5).max(0.0).floor());
            let width = column.width();
            let tall = column.inset(Pad::sides(sides(width), 0.0), |body| {
                let place = body.band(PLACE * him, |area| area.stick(Stick::Centre, [PLACE.min(area.width()), PLACE * him]));
                if let Some(place) = place.filter(|_| comes && him >= 1.0) {
                    let ([l, t], [r, b]) = place.corners();
                    cx.app.spark.visits = Some([l, t, r, b]);
                    talk::his_place(place);
                }
                body.space(UNDER_HIM * him);
                let from = body.put(|width| {
                    let from = Area::here(ui, [width, 0.0]).corners().0[1];
                    talk::welcome(ui, asks, says, seen(since, WORDS, still), width);
                    from
                });
                body.space(UNDER_WORDS);
                for (n, thing) in things.iter().enumerate() {
                    body.space(APART);
                    let seen = seen(since - n as f32 * EACH, THINGS, still);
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
