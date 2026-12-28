//! A list the disc stores once and points two elements of a tag at, given to
//! one of them as its own: a model's looks that are alike share the versions
//! they show (`variants[0].regions` and `variants[1].regions` are the same
//! bytes), so a write through one path is a write through the other.
//!
//! [`TagDoc::own_lists`] copies the lists on the way to a path, only those
//! something else of the tag reaches too, and only the way there: a list
//! beside the way stays shared until an edit goes to it. The elements keep
//! their origins, so a Save says only what differs, by the path it differs at
//! (`app/edit_lines.rs`), and a build has a list for each path as it is
//! (`workspace::edit`).
use super::*;

/// A list of the tag's: the pair that points at it and the bytes it takes.
struct Reach {
    pair: u32,
    at: u32,
    len: u32,
}

impl TagDoc {
    /// Give the lists `path` goes through room of their own where another
    /// path of the tag reaches the same ones, the list it ends on (for a
    /// change of its elements) among them. Answers how many were copied, each
    /// a step for the caller to squash with its edit.
    pub(crate) fn own_lists(&mut self, tag: TagId, path: &str) -> Result<usize, String> {
        let ends = path.char_indices().filter(|(_, c)| *c == '[').map(|(i, _)| i).chain([path.len()]);
        let mut made = 0;
        for end in ends.collect::<Vec<_>>() {
            let (at, _, f) = crate::app::tag_api::resolve(self, tag, &path[..end])?;
            let Kind::Block(child) = &f.kind else { continue };
            let pair = at + f.offset;
            let (n, a) = self.block(tag, pair, child).ok_or("the list is outside the tag's address space")?;
            if n > 0 && self.reached_twice(tag, pair, a, n * child.size) {
                self.own_list(tag, pair, child, n, a)?;
                made += 1;
            }
        }
        Ok(made)
    }

    /// Whether a list other than the one at `pair` holds any of the bytes.
    fn reached_twice(&self, tag: TagId, pair: u32, at: u32, len: u32) -> bool {
        let (Some(root), Some(t)) = (self.layout(tag), self.tag(tag)) else { return false };
        let mut found = Vec::new();
        self.reaches(tag, t.address, root, &mut std::collections::BTreeSet::new(), &mut found);
        found.iter().any(|r| r.pair != pair && r.at < at + len && at < r.at + r.len)
    }

    /// The lists under the element at `at`, each followed once.
    fn reaches(&self, tag: TagId, at: u32, layout: &Layout, seen: &mut std::collections::BTreeSet<(u32, u32)>, out: &mut Vec<Reach>) {
        for f in &layout.fields {
            let Kind::Block(child) = &f.kind else { continue };
            let pair = at + f.offset;
            let Some((n, a)) = self.block(tag, pair, child).filter(|(n, _)| *n > 0) else { continue };
            out.push(Reach { pair, at: a, len: n * child.size });
            if seen.insert((a, child.size)) {
                (0..n).for_each(|i| self.reaches(tag, a + i * child.size, child, seen, out));
            }
        }
    }

    /// Copy the `n` elements at `a` to new room and point `pair` at them. What
    /// they point to is not copied: two lists reach it, and the next step
    /// down the path finds that.
    fn own_list(&mut self, tag: TagId, pair: u32, layout: &Layout, n: u32, a: u32) -> Result<(), String> {
        if let Some(why) = self.refusal(tag).or_else(|| self.growth_refusal(tag)) {
            return Err(why.into());
        }
        let size = layout.size;
        let bytes = self.read(tag, a, n * size).ok_or("block unreadable")?;
        let from: Vec<Option<u32>> = (0..n).map(|i| self.element_origin(tag, a + i * size).ok()).collect();
        let to = self.take_room(n * size)?;
        let l = self.loaded.as_mut().ok_or("no scenario is open")?;
        l.allocs.insert(to, n);
        l.grown.insert(pair, size);
        let label = format!("own {}", layout.name);
        let mut step = Step {
            label: label.clone(),
            shape: true,
            blocks: vec![BlockEdit { tag, pair, size, live: false }],
            ..Step::default()
        };
        for (at, after) in [(to, bytes), (pair + 4, to.to_le_bytes().to_vec())] {
            let region = self.check(tag, at, after.len() as u32)?;
            let before = self.read_in(region, at, after.len() as u32).ok_or("block unreadable")?;
            step.writes.push(((region, at), before, after));
        }
        for (at, _, after) in &step.writes {
            self.put(*at, after);
        }
        step.reload.push((label, step.writes.iter().map(|((_, a), _, b)| (*a, b.len() as u32)).collect()));
        self.follow_grown(tag, pair, layout);
        let new = Origins { size, from };
        let before = self.origins.insert((tag, to), new.clone());
        step.origins = vec![((tag, to), before, Some(new))];
        self.changed_tag_step(tag, &step);
        self.push_step(tag, step);
        self.sealed = true;
        self.shape_rev += 1;
        Ok(())
    }

    /// `room` bytes of zeros past the end of the metadata: where they are.
    pub(super) fn take_room(&mut self, room: u32) -> Result<u32, String> {
        let l = self.loaded.as_mut().ok_or("no scenario is open")?;
        let at = (u64::from(l.ext_base) + l.ext.len() as u64).next_multiple_of(16);
        let end = at + u64::from(room);
        let at = u32::try_from(at)
            .ok()
            .filter(|_| end <= u64::from(u32::MAX))
            .ok_or("no address room left to grow into")?;
        l.ext.resize((end - u64::from(l.ext_base)) as usize, 0);
        Ok(at)
    }
}
