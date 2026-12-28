//! Getting started: the steps somebody takes first, and what can be made.

use super::first::{self, Pictures};
use super::{Guide, attempt, tries};
use crate::app::guide::{START, TOPICS};
use crate::ui::guide::{icon, show};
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
        let shown: Vec<_> = firsts.iter().map(|f| pictures.of(cx, f.level)).collect();
        let made: Vec<_> = TOPICS.iter().map(|topic| pictures.of(cx, topic.picture())).collect();
        let (mut to, mut hit) = (None, None);
        Area::here(ui, cx.room).scroll(ui, &format!("##guide-{START}"), |column| {
            let top = || Area::here(ui, [0.0; 2]).corners().0[1];
            let start = top();
            let far = match done.iter().filter(|d| **d).count() {
                4 => "All four are done".to_owned(),
                n => format!("{n} of 4 done"),
            };
            column.put(|w| start::section_note(ui, "First steps", &far, w));
            let ids = ["guide-step-disc", "guide-step-level", "guide-step-change", "guide-step-play"];
            let cards: Vec<StepCard<'_>> = firsts
                .iter()
                .zip(ids)
                .zip(&shown)
                .map(|((f, id), picture)| StepCard { id, name: f.name, said: &f.said, picture: *picture, icon: f.icon, act: (&f.act.0, f.act.1), off: f.off.as_deref() })
                .collect();
            to = column.put(|w| prose::step_cards(ui, &cards, &done, w));

            let make = top();
            let title = "What do you want to make?";
            let note_width = start::title_width(ui, title) + ui.calc_text_size(NOTE)[0] + 3.0 * space::LEVEL_CARD_INSET;
            if note_width <= column.width() {
                column.put(|w| start::section_note(ui, title, NOTE, w));
            } else {
                column.put(|w| start::section_note(ui, title, "", w));
                column.space(space::WORD);
                column.inset(Pad::sides(space::LEVEL_CARD_INSET, 0.0), |under| {
                    under.put(|width| crate::ui::kit::words::paragraph(ui, NOTE, t::DIM, width));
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
                    picture: made[n],
                    icon: icon(topic.page),
                    selected: n == self.picked,
                    tries,
                    off: offs[n].as_deref(),
                })
                .collect();
            let grid = top();
            hit = column.put(|w| prose::make_cards(ui, &cards, w));
            if let Some(target) = self.jump.take() {
                let top = match target {
                    0 => start,
                    1 => make,
                    n => {
                        let rows = TOPICS.len().div_ceil(self.across);
                        grid + (top() - grid) * ((n - 2) / self.across) as f32 / rows as f32
                    }
                };
                ui.set_scroll_y(top - start);
            }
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
