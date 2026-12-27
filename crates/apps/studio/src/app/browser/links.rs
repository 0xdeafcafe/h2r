//! What links to what among the open map's tags. The native build reads it
//! from the index of every map (`app::disc_search`); the page has no such
//! index, so it walks its one map a few milliseconds a frame.

use std::collections::HashMap;
use std::time::Duration;

use map::TagId;
use timeline::host_clock::Instant;

use crate::app::tag_doc::{Access, TagDoc};

/// A frame's time for the walk.
const BUDGET: Duration = Duration::from_millis(6);
/// Tags walked between two looks at the clock.
const STEP: usize = 8;

/// Every link of the map that is open, by the tag it goes to.
#[derive(Default)]
pub struct MapLinks {
    /// The tags walked, and how many the map has: other tags, or fewer,
    /// start it again.
    walked: usize,
    tags: usize,
    first: Option<TagId>,
    /// The tag at the other end and the field in it.
    used_by: HashMap<TagId, Vec<(TagId, String)>>,
    /// The tags that had edits when they were walked.
    edited: Vec<TagId>,
}

/// The tags `id` names, with the field each goes through.
pub fn uses(doc: &TagDoc, id: TagId) -> Vec<(TagId, String)> {
    let named = doc.tag(id).is_some_and(|t| !matches!(t.access, Access::None(_)));
    let links = if named { doc.tag_refs(id, None).links } else { Vec::new() };
    links.into_iter().filter(|l| l.tag != id).map(|l| (l.tag, l.via)).collect()
}

impl MapLinks {
    /// Walk on for a moment. How many tags are done, of how many, until all
    /// are.
    pub fn step(&mut self, doc: &TagDoc) -> Option<(usize, usize)> {
        let all = doc.tags();
        let first = all.first().map(|t| t.id);
        if (self.tags, self.first) != (all.len(), first) {
            *self = Self { tags: all.len(), first, ..Self::default() };
        }
        let start = Instant::now();
        while self.walked < all.len() && start.elapsed() < BUDGET {
            for t in all.iter().skip(self.walked).take(STEP) {
                for (to, field) in uses(doc, t.id) {
                    self.used_by.entry(to).or_default().push((t.id, field));
                }
                if doc.is_changed(t.id) {
                    self.edited.push(t.id);
                }
            }
            self.walked = (self.walked + STEP).min(all.len());
        }
        (self.walked < all.len()).then_some((self.walked, all.len()))
    }

    /// The tags that name `id`, with the field in each. What was edited is
    /// read again as it is now.
    pub fn used_by(&self, doc: &TagDoc, id: TagId) -> Vec<(TagId, String)> {
        let edited = |t: TagId| self.edited.contains(&t) || doc.is_changed(t);
        let kept = self.used_by.get(&id).into_iter().flatten().filter(|(from, _)| !edited(*from)).cloned();
        let now = doc.tags().iter().filter(|t| edited(t.id)).flat_map(|t| {
            uses(doc, t.id).into_iter().filter(|(to, _)| *to == id).map(|(_, field)| (t.id, field))
        });
        kept.chain(now).collect()
    }
}
