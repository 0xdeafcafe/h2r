//! The plants laid on the open level, on their way to the renderer's
//! process (docs/apps/studio/editor-scenario.md, "Plants"): those the
//! document has, and those of the stroke in hand as it is drawn. A built
//! map has the document's plants of its own, so the process is told which
//! those are and draws them once.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use ::content::plants_doc::PlantRow;
use ::level_view::wire::{PLANT_BYTES, PlantSet, PlantsParams};

use crate::app::App;

/// The class every set's name begins with (`DECR:<tag path>`).
const CLASS: &str = "DECR:";

/// Which of a set's plants a list is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Whose {
    /// The document's, as they are laid.
    Document,
    /// Those of the stroke in hand.
    Hand,
    /// The document's as it opened: a map built with it has these of its
    /// own, which are not drawn there.
    Built,
}

/// The plants of each set, by its tag's path.
pub(super) type Sets = BTreeMap<(String, Whose), Arc<Vec<PlantRow>>>;

/// The sets whose plants changed, each whole. One with none has none any
/// more.
#[derive(Debug, Default)]
pub(super) struct Laid(Sets);

impl Laid {
    /// What the process lacks of the level's plants; `there` is what it has.
    pub(super) fn of(app: &App, there: &mut Sets) -> Option<Self> {
        let lists = [(Whose::Built, app.session.opened_plants()), (Whose::Document, app.session.plants())];
        let laid = lists.into_iter().flat_map(|(whose, p)| p.into_iter().flat_map(|p| &p.0).map(move |s| (whose, s)));
        let laid = laid.filter(|(_, s)| !s.plants.is_empty()).map(|(whose, s)| (&*s.set, whose, Arc::clone(&s.plants)));
        let hand = app.desk().plants_in_hand();
        let hand = hand.iter().map(|(set, rows)| (&**set, Whose::Hand, Arc::clone(rows)));
        let now = laid.chain(hand).filter_map(|(set, whose, rows)| Some(((set.strip_prefix(CLASS)?.to_owned(), whose), rows)));
        Self::between(there, now.collect())
    }

    /// What differs from `there`, which `now` takes the place of.
    fn between(there: &mut Sets, now: Sets) -> Option<Self> {
        let same = |a: &Arc<Vec<PlantRow>>, b: &Arc<Vec<PlantRow>>| Arc::ptr_eq(a, b) || a == b;
        let gone = there.keys().filter(|key| !now.contains_key(*key)).map(|key| (key.clone(), Arc::default()));
        let new = now.iter().filter(|(key, rows)| !there.get(*key).is_some_and(|had| same(had, rows)));
        let changed: Sets = gone.chain(new.map(|(key, rows)| (key.clone(), Arc::clone(rows)))).collect();
        *there = now;
        (!changed.is_empty()).then_some(Self(changed))
    }

    /// Takes in `newer`: a set still waiting goes as it is by then.
    pub(super) fn merge(&mut self, mut newer: Self) {
        self.0.append(&mut newer.0);
    }

    /// The call that brings them over, all at once so a stroke that ends
    /// is never seen twice or not at all. The files go in `dir`, and the
    /// process has read them when it answers.
    pub(super) fn call(&self, serial: u64, dir: &Path) -> Result<PlantsParams, String> {
        let mut sets = Vec::with_capacity(self.0.len());
        for (i, ((tag, whose), rows)) in self.0.iter().enumerate() {
            let file = if rows.is_empty() {
                None
            } else {
                let file = dir.join(format!("plants-{i}.f32"));
                std::fs::write(&file, bytes(rows)).map_err(|e| format!("writing {}: {e}", file.display()))?;
                Some(file)
            };
            sets.push(PlantSet { tag: tag.clone(), held: *whose == Whose::Hand, built: *whose == Whose::Built, file });
        }
        Ok(PlantsParams { serial, sets })
    }
}

fn bytes(rows: &[PlantRow]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rows.len() * PLANT_BYTES);
    for p in rows {
        for v in p.at.iter().chain(&p.up).chain([&p.turn, &p.size, &p.tint]) {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    out
}

/// The names Studio has for the sets the process draws.
pub(super) fn drawn(paths: &[String]) -> impl Iterator<Item = String> + '_ {
    paths.iter().map(|path| format!("{CLASS}{path}"))
}

#[cfg(test)]
mod tests {
    use super::super::super::testing::Temp;
    use super::Whose::{Built, Document, Hand};
    use super::*;

    fn row(x: f32) -> PlantRow {
        PlantRow { at: [x, 2.0, 3.0], up: [0.0, 0.0, 1.0], turn: 0.5, size: 0.25, tint: 0.75 }
    }

    fn sets(of: &[(&str, Whose, &[f32])]) -> Sets {
        of.iter().map(|(tag, whose, xs)| (((*tag).to_owned(), *whose), Arc::new(xs.iter().map(|x| row(*x)).collect()))).collect()
    }

    #[test]
    fn only_the_sets_that_changed_go_and_a_stroke_ends_with_what_it_laid() {
        let mut there = Sets::new();
        assert!(Laid::between(&mut there, Sets::new()).is_none());
        let laid = [("moss", Document, &[1.0][..]), ("reeds", Document, &[2.0][..])];
        assert_eq!(Laid::between(&mut there, sets(&laid)).unwrap().0.len(), 2);
        assert!(Laid::between(&mut there, sets(&laid)).is_none(), "the same");

        let stroke = [laid[0], laid[1], ("reeds", Hand, &[3.0][..])];
        let mut waits = Laid::between(&mut there, sets(&stroke)).unwrap();
        assert_eq!(waits.0, sets(&[("reeds", Hand, &[3.0])]));
        let done = [laid[0], ("reeds", Document, &[2.0, 3.0][..])];
        waits.merge(Laid::between(&mut there, sets(&done)).unwrap());
        assert_eq!(waits.0, sets(&[("reeds", Document, &[2.0, 3.0]), ("reeds", Hand, &[])]));
    }

    #[test]
    fn what_a_document_opened_with_is_told_once() {
        let mut there = Sets::new();
        let opened = ("reeds", Built, &[1.0, 2.0][..]);
        let first = Laid::between(&mut there, sets(&[opened, ("reeds", Document, &[1.0, 2.0])])).unwrap();
        assert_eq!(first.0.len(), 2);
        // One taken off is gone from the document's list alone.
        let less = Laid::between(&mut there, sets(&[opened, ("reeds", Document, &[2.0])])).unwrap();
        assert_eq!(less.0, sets(&[("reeds", Document, &[2.0])]));
    }

    #[test]
    fn plants_cross_as_files_the_process_reads() {
        let t = Temp::new("level-view-plants");
        let laid = Laid(sets(&[("moss", Document, &[]), ("reeds", Hand, &[3.0, 4.0]), ("reeds", Built, &[5.0])]));
        let call = laid.call(7, &t.0).unwrap();
        assert_eq!(call.serial, 7);
        let [moss, reeds, built] = call.sets.as_slice() else { panic!("{call:?}") };
        assert_eq!((moss.tag.as_str(), moss.held, moss.built, &moss.file), ("moss", false, false, &None));
        assert_eq!((reeds.tag.as_str(), reeds.held, reeds.built), ("reeds", true, false));
        assert_eq!((built.tag.as_str(), built.held, built.built), ("reeds", false, true));
        let bytes = std::fs::read(reeds.file.as_ref().unwrap()).unwrap();
        assert_eq!(bytes.len(), 2 * PLANT_BYTES);
        let read: Vec<f32> = bytes.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
        assert_eq!(read[..9], [3.0, 2.0, 3.0, 0.0, 0.0, 1.0, 0.5, 0.25, 0.75]);
        assert_eq!(read[9], 4.0);
        assert_eq!(drawn(&["reeds".to_owned()]).collect::<Vec<_>>(), ["DECR:reeds"]);
    }
}
