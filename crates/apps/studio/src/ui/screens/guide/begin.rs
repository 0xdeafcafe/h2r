//! Getting started: the steps somebody takes first, and what can be made.

use super::first::{self, Pictures};
use super::{Guide, attempt, tries};
use crate::app::guide::{START, TOPICS};
use crate::ui::guide::{icon, show};
use crate::ui::kit::game_art::GameArt;
use crate::ui::kit::layout::{Area, Pad};
use crate::ui::kit::prose::{self, MakeCard, MakeHit, StepCard};
use crate::ui::kit::start;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, space};
use crate::ui::shell::Cx;

const NOTE: &str = "Read tells you how. Try it opens the real editor on something you can't break.";

impl Guide {
    pub(super) fn begin(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let pictures = Pictures::read(cx.app);
        let (firsts, done) = first::steps(cx.app, &pictures);
        let offs = cx.app.try_offs();
        let playing = cx.app.loaded_map().map(str::to_owned);
        let shown: Vec<_> = firsts.iter().map(|f| {
            let level = if matches!(f.icon, super::Icon::Play) { playing.as_deref().unwrap_or(f.level) } else { f.level };
            pictures.of(cx, level)
        }).collect();
        let made: Vec<_> = TOPICS.iter().map(|topic| pictures.of(cx, topic.picture())).collect();
        let (mut to, mut hit) = (None, None);
        Area::here(ui, cx.room).scroll(ui, &format!("##guide-{START}"), |column| {
            let jump = self.jump.take();
            let far = format!("{} of {} done", done.iter().filter(|d| **d).count(), done.len());
            column.put(|width| {
                if jump == Some(0) {
                    ui.set_scroll_y(0.0);
                }
                start::section_note(ui, "First steps", &far, width);
            });
            let ids = ["guide-step-disc", "guide-step-level", "guide-step-change", "guide-step-play"];
            let cards: Vec<StepCard<'_>> = firsts
                .iter()
                .zip(ids)
                .zip(&shown)
                .map(|((f, id), picture)| StepCard {
                    id, name: f.name, said: &f.said, picture: *picture, icon: f.icon,
                    act: (&f.act.0, f.act.1), act_icon: matches!(f.icon, super::Icon::Play).then_some(f.icon),
                    off: f.off.as_deref(),
                })
                .collect();
            to = column.put(|w| prose::step_cards(ui, &cards, &done, w));

            let title = "What do you want to make?";
            let fits = start::title_width(ui, title) + ui.calc_text_size(NOTE)[0] + 3.0 * start::INSET <= column.width();
            if jump == Some(1) {
                column.scroll_to_next();
            }
            column.put(|width| {
                start::section_note(ui, title, if fits { NOTE } else { "" }, width);
            });
            if !fits {
                column.inset(Pad::sides(start::INSET, space::WORD), |under| {
                    under.put(|width| prose::say(ui, t::DIM, NOTE, width));
                });
            }
            self.across = prose::makes_across(column.width());
            let ids = TOPICS.iter().map(|topic| (format!("guide-make-{}", topic.id), tries(topic))).collect::<Vec<_>>();
            let cards: Vec<MakeCard<'_>> = TOPICS
                .iter()
                .zip(&ids)
                .enumerate()
                .map(|(n, (topic, (id, tries)))| MakeCard {
                    id,
                    tip: Tip::new(topic.name, topic.lead),
                    said: topic.line,
                    picture: made[n].or_else(|| GameArt::of_topic(topic.id)?.picture()),
                    icon: icon(topic.page),
                    selected: n == self.picked,
                    tries,
                    off: offs[n].as_deref(),
                })
                .collect();
            let reveal = jump.and_then(|n| n.checked_sub(2));
            hit = column.put(|width| prose::make_cards(ui, &cards, width, reveal));
        });
        if let Some(n) = to {
            first::go(cx, n);
        }
        match hit {
            Some(MakeHit::Pick(n)) => {
                self.picked = n;
                if !self.fit { cx.show_pane(super::OPENS); }
            }
            Some(MakeHit::Read(n)) => {
                self.picked = n;
                show(cx.app, TOPICS[n].page);
            }
            Some(MakeHit::Try(n)) => {
                self.picked = n;
                attempt(cx, &TOPICS[n]);
            }
            None => {}
        }
    }
}
