//! How a water the level came with, or a placed one, meets its bank: the rows
//! Shore, Foam at edges, Foam reaches and Clear to. Water poured here has the
//! same rows on its look ([`super::look`]).

use level_packs::water_authored::{Shore, ShoreKind};

use super::told;
use crate::app::water::Bank;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Combo, Number};
use crate::ui::kit::tips::Tip;
use crate::ui::screens::world::land::{self, Draft};
use crate::ui::shell::Cx;

/// How far down one sees into Halo 3's water as its look has it, world units.
const CLEAR: f32 = 6.66;

/// The row's tip, for a look too.
pub(super) const TIP: &str = "Where its calm shallows, its foam and its clear edge come from";

/// The values on their way to the water.
#[derive(Default)]
pub(super) struct Edge {
    of: String,
    foam: Draft<f32>,
    reach: Draft<f32>,
    clear: Draft<f32>,
}

/// What can be picked for water with this bank, and its words.
fn kinds(bank: Bank) -> &'static [ShoreKind] {
    match bank {
        Bank::Ours => &ShoreKind::ALL,
        // Nothing measured is as good as what was painted.
        Bank::Painted => &[ShoreKind::Made, ShoreKind::None],
    }
}

/// Where the kind a water has stands among [`kinds`].
fn at(kinds: &[ShoreKind], kind: ShoreKind) -> usize {
    kinds.iter().position(|k| *k == kind).unwrap_or(0)
}

/// Why foam at the edges cannot be changed.
fn no_foam(bank: Bank, kind: ShoreKind) -> Option<&'static str> {
    match (bank, kind) {
        (_, ShoreKind::None) => Some("It has no shore"),
        (Bank::Painted, _) => Some("Its level's own picture says where its foam lies"),
        (Bank::Ours, ShoreKind::Made) => Some("Its shore is as it was made"),
        (Bank::Ours, ShoreKind::Measured) => None,
    }
}

impl Edge {
    /// The rows of the water with this key. `all` is whether a change is for
    /// all of the level's water.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, key: &str, all: bool) {
        let ui = cx.ui;
        if self.of != key {
            *self = Self { of: key.to_owned(), ..Self::default() };
        }
        let was = cx.app.water.shore_of(key);
        let (bank, off) = match cx.app.water_picked_bank() {
            Ok(bank) => (bank, None),
            Err(why) => (Bank::Ours, Some(why)),
        };
        let mut next = was;
        let kinds = kinds(bank);
        let words: Vec<&str> = kinds.iter().map(|kind| kind.words()).collect();
        let on = at(kinds, was.kind);
        let tip = Tip::new("Shore", TIP);
        land::property(ui, "water-shore", tip, None, |w| {
            if let Some(n) = Combo::new("water-shore", tip, words[on], w).off(off).choose(ui, &words, on) {
                next.kind = kinds[n];
            }
        });
        let number = |draft: &mut Draft<f32>, id: &'static str, tip: Tip<'static>, now: f32, ends: [f32; 2], step: f32, unit: &'static str, off: Option<&'static str>| {
            draft.show(ui, &now, |v| {
                let mut changed = false;
                land::property(ui, id, tip, None, |w| {
                    changed = Number::new(id, tip, w).ends(ends).step(step, 2).unit(unit).off(off).show(ui, v);
                });
                changed
            })
        };
        let still = off.or_else(|| no_foam(bank, was.kind));
        let tip = Tip::new("Foam at edges", "How much lies along the shore");
        next.foam = number(&mut self.foam, "water-shore-foam", tip, was.foam, [0.0, 1.0], 0.01, "", still).unwrap_or(next.foam);
        let tip = Tip::new("Foam reaches", "How far out from the shore it lies");
        next.reach = number(&mut self.reach, "water-shore-reach", tip, was.reach, [0.0, 20.0], 0.02, "units", still).unwrap_or(next.reach);
        let tip = Tip::new("Clear to", "How far down one sees into it");
        let clear = number(&mut self.clear, "water-shore-clear", tip, was.clear.unwrap_or(CLEAR), [0.05, 60.0], 0.02, "units", off);
        next.clear = clear.or(next.clear);
        if next != was {
            let done = cx.app.water_set_shore(next, all);
            told(cx.app, done);
        }
        if bank == Bank::Painted && off.is_none() && was.kind != ShoreKind::None {
            land::say(ui, Level::Info, "Its shore is the one its level came with");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_painted_shore_is_kept_or_left_out_and_ours_has_all_three() {
        let words = |bank| kinds(bank).iter().map(|k| k.words()).collect::<Vec<_>>();
        assert_eq!(words(Bank::Ours), ["Measured from the ground", "As made", "None"]);
        assert_eq!(words(Bank::Painted), ["As made", "None"]);
        assert_eq!(at(kinds(Bank::Painted), Shore::default().kind), 0, "nobody chose: it is as it was made");
        assert_eq!(at(kinds(Bank::Ours), ShoreKind::None), 2);
    }

    #[test]
    fn foam_is_changed_only_where_it_is_measured() {
        assert_eq!(no_foam(Bank::Ours, ShoreKind::Measured), None);
        for (bank, kind) in [(Bank::Ours, ShoreKind::Made), (Bank::Ours, ShoreKind::None), (Bank::Painted, ShoreKind::Measured)] {
            assert!(no_foam(bank, kind).is_some(), "{bank:?} {kind:?}");
        }
    }
}
