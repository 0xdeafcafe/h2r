//! A value of the Saved layer that another hand wrote: History put a package
//! back while the map is open (docs/apps/studio/editor-tags.md, "The
//! document"). The draft over it stays.
use super::*;

/// What [`TagDoc::take_saved`] did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TookSaved {
    /// How many places show another value.
    pub shown: usize,
    /// The places that have an unsaved edit, which is still what they show.
    pub kept: Vec<(TagId, u32)>,
}

impl TagDoc {
    /// Make `writes`, each one field, the Saved values of their places. One
    /// with no edit shows its new value, all of them as one step called
    /// `label`, so Undo has the values before as edits. One with an unsaved
    /// edit goes on showing that; undoing the edit comes to the new value.
    /// All, or none where one is outside the map.
    pub fn take_saved(&mut self, label: &str, writes: Vec<TagBytes>) -> Result<TookSaved, String> {
        let mut checked = Vec::new();
        for (tag, address, bytes) in writes {
            let len = u32::try_from(bytes.len()).map_err(|_| "too long")?;
            let region = self.tag(tag).ok_or("no such tag")?.region();
            let there = self.loaded.as_ref().is_some_and(|l| l.src_range(region, address, len).is_some());
            if !there {
                return Err(format!("{address:#x} is outside the tag's address space"));
            }
            checked.push((tag, (region, address), len, bytes));
        }
        let mut out = TookSaved::default();
        let mut step = Step { label: label.to_owned(), ..Step::default() };
        let mut tags = Vec::new();
        for (tag, at, len, bytes) in checked {
            let source = self.loaded.as_ref().and_then(|l| l.src_range(at.0, at.1, len)).map(<[u8]>::to_vec);
            let (Some(saved), Some(shown)) = (source, self.read_in(at.0, at.1, len)) else { continue };
            if saved == bytes {
                continue;
            }
            self.put(at, &bytes);
            if let Some(l) = self.loaded.as_mut() {
                l.fold(at.0, &(at.1..at.1 + len).collect::<Vec<u32>>());
            }
            if shown == saved {
                self.changed(Class::Field, Some(tag), vec![(at.1, len)], label);
                step.writes.push((at, saved, bytes));
                tags.push(tag);
                continue;
            }
            self.put(at, &shown);
            self.saved_moved(at, &saved, &bytes);
            if shown != bytes {
                out.kept.push((tag, at.1));
            }
        }
        out.shown = step.writes.len();
        if !step.writes.is_empty() {
            step.tag = tags.first().copied().filter(|first| tags.iter().all(|tag| tag == first));
            step.serial = self.next_step();
            self.undo.push(step);
            self.forget_redo_against_last();
        }
        self.sealed = true;
        self.rev += 1;
        Ok(out)
    }

    /// The Saved bytes at `at` were `was` and are `is`: the edit that was made
    /// over them comes back to the new ones when it is undone, and so does
    /// the one Redo would make over them.
    fn saved_moved(&mut self, at: (Region, u32), was: &[u8], is: &[u8]) {
        for step in self.undo.iter_mut().rev() {
            if step.begins_at(at, was, is) == Some(true) {
                break;
            }
        }
        for step in self.redo.iter_mut().rev() {
            if step.begins_at(at, was, is).is_some() {
                break;
            }
        }
    }
}

impl Step {
    /// Where the step wrote over the bytes at `at`, and they were `was`
    /// before it, have them be `is` before it. `None` where it wrote
    /// elsewhere, `Some(false)` where they were something else.
    fn begins_at(&mut self, (region, address): (Region, u32), was: &[u8], is: &[u8]) -> Option<bool> {
        let end = address + was.len() as u32;
        let mut met = None;
        for ((of, a), before, _) in &mut self.writes {
            let (from, to) = (address.max(*a), end.min(*a + before.len() as u32));
            if *of != region || from >= to {
                continue;
            }
            let here = (from - *a) as usize..(to - *a) as usize;
            let there = (from - address) as usize..(to - address) as usize;
            let same = before[here.clone()] == was[there.clone()];
            if same {
                before[here].copy_from_slice(&is[there]);
            }
            met = Some(met.unwrap_or(false) || same);
            if same {
                break;
            }
        }
        met
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(at: u32, before: [u8; 4], after: [u8; 4]) -> Step {
        Step { writes: vec![((Region::Metadata, at), before.to_vec(), after.to_vec())], ..Step::default() }
    }

    #[test]
    fn only_the_newest_edit_over_the_old_value_begins_at_the_new_one() {
        let mut doc = TagDoc::default();
        // Saved as 9, then edited to 11 and on to 12.
        doc.undo = vec![step(0x10, [7; 4], [9; 4]), step(0x10, [9; 4], [11; 4]), step(0x10, [11; 4], [12; 4])];
        doc.redo = vec![step(0x20, [9; 4], [1; 4]), step(0x10, [9; 4], [2; 4])];
        doc.saved_moved((Region::Metadata, 0x10), &[9; 4], &[5; 4]);
        let before = |steps: &[Step]| steps.iter().map(|s| s.writes[0].1[0]).collect::<Vec<u8>>();
        assert_eq!(before(&doc.undo), [7, 5, 11]);
        assert_eq!(before(&doc.redo), [9, 5]);
    }

    #[test]
    fn a_step_over_more_than_the_value_changes_in_it_alone() {
        let mut wide = Step { writes: vec![((Region::Metadata, 0x0e), vec![1, 1, 9, 9, 9, 9, 1], vec![0; 7])], ..Step::default() };
        assert_eq!(wide.begins_at((Region::Metadata, 0x10), &[9; 4], &[5; 4]), Some(true));
        assert_eq!(wide.writes[0].1, [1, 1, 5, 5, 5, 5, 1]);
        assert_eq!(wide.begins_at((Region::Metadata, 0x40), &[9; 4], &[5; 4]), None);
        assert_eq!(wide.begins_at((Region::Metadata, 0x10), &[9; 4], &[6; 4]), Some(false));
    }
}
