//! Settings > Assistant: the most that paid pictures may cost in a month
//! (`ai/budget.rs`, docs/apps/studio/concepts.md, "Spend"). Claude, Codex and
//! Ollama are never billed by the picture, so OpenAI alone has a number.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::ai::budget;
use crate::concepts::OPENAI;
use crate::ui::kit::field::Number;
use crate::ui::kit::form::Property;
use crate::ui::kit::tips::Tip;
use crate::ui::shell::Cx;

/// How long what was read from the disk is shown before it is read again: an
/// agent or another window may spend or set it too.
const KEPT: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Month {
    most: f32,
    spent: f64,
}

impl Month {
    fn read(root: &Path, day: &str) -> Self {
        let month = &day[..day.len().min(7)];
        Self { most: budget::cap(root, OPENAI) as f32, spent: budget::spent(root, Some(OPENAI), month) }
    }

    fn words(&self) -> String {
        format!("US${:.2} spent this month. Concept paintings that would cost more are not made until you say so.", self.spent)
    }
}

/// Whole cents, and never less than nothing.
fn cents(most: f32) -> f64 {
    (f64::from(most.max(0.0)) * 100.0).round() / 100.0
}

#[derive(Default)]
pub(super) struct Spending {
    read: Option<(Instant, Month)>,
}

impl Spending {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let root = cx.app.ai.root();
        let mut month = match self.read {
            Some((at, month)) if at.elapsed() < KEPT => month,
            _ => Month::read(&root, &budget::today()),
        };
        let tip = Tip::new("OpenAI, most a month", "What concept paintings made with your OpenAI key may cost in a month");
        let mut changed = false;
        let note = month.words();
        Property { id: "settings-spending", tip, note: &note, ..Property::default() }.form(ui, |w, _| {
            changed = Number::new("settings-spending-most", tip, w).step(1.0, 2).unit("US$").usual(budget::DEFAULT_CAP_USD as f32)
                .show(ui, &mut month.most);
        });
        if !changed {
            if self.read.is_none_or(|(at, _)| at.elapsed() >= KEPT) {
                self.read = Some((Instant::now(), month));
            }
            return;
        }
        let most = cents(month.most);
        if let Err(why) = budget::set_cap(&root, OPENAI, most) {
            cx.app.error(format!("The setting was not kept: {}", why.message()));
            self.read = None;
            return;
        }
        month.most = most as f32;
        self.read = Some((Instant::now(), month));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::map_cards_tests::Temp;

    #[test]
    fn the_most_for_a_month_is_the_one_that_is_kept() {
        let t = Temp::new("spending");
        assert_eq!(Month::read(&t.0, "2026-12-29"), Month { most: 50.0, spent: 0.0 });
        budget::set_cap(&t.0, OPENAI, cents(12.35)).unwrap();
        let entry = |day: &str| budget::Entry { t: 0, day: day.into(), provider: OPENAI.into(), kind: "concept".into(), usd: 1.5, job: 1 };
        for day in ["2026-11-30", "2026-12-02"] {
            budget::record(&t.0, &entry(day)).unwrap();
        }
        let month = Month::read(&t.0, "2026-12-29");
        assert_eq!(month, Month { most: 12.35, spent: 1.5 }, "last month's is over");
        assert!(month.words().starts_with("US$1.50 spent this month"));
        assert_eq!(cents(-4.0), 0.0);
    }
}
