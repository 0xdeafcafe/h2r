//! A step of the tags put back on its own while later ones stand
//! (docs/apps/studio/studio-flow.md, "What was changed during play"): a step
//! that writes what was there before it, so that Undo brings the change back.
//! A step that adds a tag, a model or a string is not one of these: Undo
//! takes those ([`TagDoc::undo_step`]).
use super::*;

impl Step {
    /// Its bytes and its lists are all there is to it.
    fn is_plain(&self) -> bool {
        self.strings.is_empty() && self.made.is_empty() && self.gone.is_empty() && self.brought.is_none() && self.brought_append.is_none()
    }

    fn reversed(&self, label: String) -> Step {
        Step {
            label,
            writes: self.writes.iter().rev().map(|(at, before, after)| (*at, after.clone(), before.clone())).collect(),
            reload: self.reload.clone(),
            shape: self.shape,
            tag: self.tag,
            blocks: self.blocks.clone(),
            origins: self.origins.iter().rev().map(|(key, before, after)| (*key, after.clone(), before.clone())).collect(),
            ..Step::default()
        }
    }
}

impl TagDoc {
    /// The steps that were put back, each with the step that did it, while
    /// both stand.
    pub(crate) fn put_back_steps(&self) -> impl Iterator<Item = (u64, u64)> {
        self.pairs.iter().copied().filter(|(step, by)| self.has_step(*step, true) && self.has_step(*by, true))
    }

    /// Whether step `serial` can be put back by a step of its own, once
    /// nothing is on top of it.
    pub(crate) fn puts_back(&self, serial: u64) -> bool {
        self.undo.iter().any(|s| s.serial == serial && s.is_plain())
    }

    /// Why step `serial` can't be put back now.
    pub(crate) fn put_back_refusal(&self, serial: u64) -> Option<String> {
        let Some(i) = self.undo.iter().position(|s| s.serial == serial) else {
            return Some("It is not one of the level's changes any more".into());
        };
        if self.put_back_steps().any(|(step, _)| step == serial) {
            return Some("It is put back already".into());
        }
        // A step and what put it back came to nothing between them.
        let gone: Vec<u64> = self.put_back_steps().flat_map(|(step, by)| [step, by]).collect();
        let step = &self.undo[i];
        let later = self.undo[i + 1..].iter().find(|later| !gone.contains(&later.serial) && conflicts(later, step))?;
        Some(format!("A later change is on top of it ({}): put that back first", later.label))
    }

    /// Puts step `serial` back as a step called `label`. The new step's
    /// number.
    pub(crate) fn put_back(&mut self, serial: u64, label: String) -> Result<u64, String> {
        if let Some(why) = self.put_back_refusal(serial) {
            return Err(why);
        }
        let step = self.undo.iter().find(|s| s.serial == serial).filter(|s| s.is_plain());
        let mut back = step.ok_or("It brought something new with it: Undo takes it back")?.reversed(label);
        back.serial = self.next_step();
        let by = back.serial;
        self.redo.push(back);
        self.redo_at(self.redo.len() - 1);
        self.forget_redo_against_last();
        self.pairs.push((serial, by));
        Ok(by)
    }

    /// The tag step `serial` changed, `None` for a step over several, and
    /// the addresses it wrote.
    pub(crate) fn step_reach(&self, serial: u64) -> Option<(Option<TagId>, Vec<(u32, u32)>)> {
        self.undo.iter().find(|s| s.serial == serial).map(|s| (s.tag, s.ranges()))
    }

    /// Whether something step `serial` wrote is not saved.
    pub(crate) fn step_unsaved(&self, serial: u64) -> bool {
        let (Some(step), Some(l)) = (self.undo.iter().find(|s| s.serial == serial), self.loaded.as_ref()) else { return false };
        let differs = |((region, at), _, after): &((Region, u32), Vec<u8>, Vec<u8>)| {
            let end = at.saturating_add(after.len() as u32);
            end > l.ext_base && *region == Region::Metadata || l.overlay.get(region).is_some_and(|bytes| bytes.range(*at..end).next().is_some())
        };
        !step.is_plain() || step.writes.iter().any(differs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two steps of one tag that write apart, and one over the first.
    #[test]
    fn only_a_later_step_over_the_same_bytes_is_in_the_way() {
        let mut doc = TagDoc::default();
        let write = |at: u32, before: u8, after: u8, serial| Step {
            label: format!("set {at:#x} to {after}"),
            writes: vec![((Region::Metadata, at), vec![before; 4], vec![after; 4])],
            tag: Some(TagId(1)),
            serial,
            ..Step::default()
        };
        doc.undo = vec![write(0x10, 0, 1, 1), write(0x20, 0, 2, 2), write(0x10, 1, 3, 3)];
        assert_eq!(doc.put_back_refusal(2), None);
        let why = doc.put_back_refusal(1).unwrap();
        assert!(why.contains("set 0x10 to 3"), "{why}");

        // What put the later one back is on top too, and the two came to nothing.
        doc.undo.push(write(0x10, 3, 1, 4));
        assert!(doc.put_back_refusal(1).is_some());
        doc.pairs.push((3, 4));
        assert_eq!(doc.put_back_refusal(1), None);
        assert_eq!(doc.put_back_refusal(3).as_deref(), Some("It is put back already"));
        assert_eq!(doc.put_back_steps().collect::<Vec<_>>(), [(3, 4)]);
        // Undo took it: the change stands again.
        doc.undo.pop();
        assert_eq!((doc.put_back_steps().count(), doc.put_back_refusal(3)), (0, None));
    }

    #[test]
    fn a_step_with_something_new_is_undos() {
        let mut doc = TagDoc::default();
        doc.undo = vec![Step { strings: vec!["a".into()], serial: 1, ..Step::default() }];
        assert!(!doc.puts_back(1));
        assert!(doc.put_back(1, "put back".into()).is_err());
        assert_eq!(doc.undo.len(), 1);
    }
}
