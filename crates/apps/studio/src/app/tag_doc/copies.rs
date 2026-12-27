//! A tag of the document that the map does not hold: a copy of one it does,
//! which a package's build adds (a `new` patch,
//! docs/tools/workspace/tag-workspace.md, "New from this and Bring into").
//!
//! The copy is laid in one piece, its lists and data with it, in the room
//! past the end of the metadata that grown lists take. It is read and edited
//! like any other tag, and what is done to it touches nothing of the tag it
//! came from. A map file never has it: the save of a map writes no address
//! there, and only another copy may name it.
use super::*;

/// What a copy is a copy of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Copied {
    /// Itself, for a tag that is a copy of none: one a package makes from a
    /// mesh file ([`super::brought`]).
    pub like: TagId,
    /// A package makes it: it is there again when the map is opened.
    pub filed: bool,
}

/// The bytes a copy is made of.
struct Lay<'a> {
    doc: &'a TagDoc,
    from: TagId,
    /// The virtual address of the first byte.
    base: u32,
    bytes: Vec<u8>,
}

impl Lay<'_> {
    /// Lay `n` elements of `size` bytes, the first at `from`: where they are.
    fn put(&mut self, from: u32, n: u32, size: u32) -> Result<usize, String> {
        let bytes = n.checked_mul(size).and_then(|len| self.doc.read_disc(self.from, from, len));
        let bytes = bytes.ok_or_else(|| format!("a list at {from:#x} is outside the tag's address space"))?;
        self.bytes.resize(self.bytes.len().next_multiple_of(16), 0);
        let at = self.bytes.len();
        self.bytes.extend(bytes);
        Ok(at)
    }

    /// Lay what the element at `at` points to, and point it there.
    fn follow(&mut self, at: usize, layout: &Layout) -> Result<(), String> {
        for f in &layout.fields {
            let child = match &f.kind {
                Kind::Block(child) => Some(child),
                Kind::Data => None,
                _ => continue,
            };
            let pair = at + f.offset as usize;
            let words = self.bytes.get(pair..pair + 8).ok_or_else(|| format!("{} is past the element's end", f.name))?;
            let (n, from) = (u32_at(words), u32_at(&words[4..]));
            if n == 0 {
                self.bytes[pair..pair + 8].fill(0);
                continue;
            }
            let size = child.map_or(1, |c| c.size);
            let to = self.put(from, n, size)?;
            let address = u32::try_from(to).ok().and_then(|to| self.base.checked_add(to)).ok_or("no address room left")?;
            self.bytes[pair + 4..pair + 8].copy_from_slice(&address.to_le_bytes());
            if let Some(child) = child {
                for i in 0..n as usize {
                    self.follow(to + i * size as usize, child)?;
                }
            }
        }
        Ok(())
    }
}

impl TagDoc {
    /// Put a copy of `like`, as the disc has it, in the document as `path`,
    /// with the id `id`, which no tag has. One undo step.
    pub(crate) fn copy_tag(&mut self, like: TagId, id: TagId, path: &str, filed: bool) -> Result<(), String> {
        let from = self.tag(like).ok_or("no such tag")?.clone();
        if let Access::Read(why) | Access::None(why) = from.access {
            return Err(format!("{}: {why}", from.name));
        }
        if from.bsp.is_some() {
            return Err(format!("{} is part of the level's structure", from.name));
        }
        if self.tag(id).is_some() {
            return Err(format!("{:#010x} is a tag already", id.0));
        }
        if self.tags().iter().any(|t| t.group == from.group && t.name.eq_ignore_ascii_case(path)) {
            return Err(format!("there is a tag {path} already"));
        }
        let layout = self.layout(like).ok_or(NO_LAYOUT)?.clone();
        let l = self.loaded.as_ref().ok_or("no scenario is open")?;
        let base = (u64::from(l.ext_base) + l.ext.len() as u64).next_multiple_of(16);
        let base = u32::try_from(base).map_err(|_| "no address room left")?;
        let mut lay = Lay { doc: self, from: like, base, bytes: Vec::new() };
        lay.put(from.address, 1, layout.size)?;
        lay.follow(0, &layout)?;
        let bytes = lay.bytes;
        let size = u32::try_from(bytes.len()).ok().filter(|n| base.checked_add(*n).is_some()).ok_or("no address room left")?;
        let entry = TagEntry { id, name: path.to_owned(), address: base, size, elsewhere: None, ..from };
        let l = self.loaded.as_mut().expect("open");
        l.ext.resize((base - l.ext_base) as usize, 0);
        l.ext.extend(bytes);
        let made = (entry, Copied { like, filed });
        l.add_copy(made.clone());
        let step = Step {
            label: format!("copy {}", from.name),
            shape: true,
            made: vec![made],
            ..Step::default()
        };
        self.changed_tag_step(id, &step);
        self.push_step(id, step);
        self.sealed = true;
        self.rev += 1;
        self.shape_rev += 1;
        Ok(())
    }

    /// Make the edits of the copy just made the bytes it starts from: a
    /// package before its own has them.
    pub(crate) fn copy_base(&mut self, id: TagId) {
        let Some(at) = self.tag(id).map(|t| t.address) else { return };
        self.settle_tag(id);
        // The room from there on is its own: nothing took any since.
        if let Some(disc) = self.loaded.as_mut().and_then(|l| l.disc.get_mut(&Region::Metadata)) {
            drop(disc.split_off(&at));
        }
    }

    /// An id for a copy in a document with no level to give it one.
    pub(crate) fn copy_id(&self) -> TagId {
        (0u32..)
            .map(|n| TagId(0xffff_0000 | n))
            .find(|id| self.tag(*id).is_none())
            .expect("a map has under 65535 tags")
    }

    /// What `id` is a copy of; `None` for a tag of the map.
    pub(crate) fn copied(&self, id: TagId) -> Option<Copied> {
        self.loaded.as_ref()?.copies.get(&id).copied()
    }

    /// The map's own tag that `id` is, or is a copy of, or the tag a mesh
    /// file made it.
    pub(crate) fn root_like(&self, id: TagId) -> TagId {
        let mut at = id;
        while let Some(c) = self.copied(at).filter(|c| c.like != at) {
            at = c.like;
        }
        at
    }

    /// The document's copies, in the order they were made.
    pub(crate) fn copies(&self) -> Vec<(TagId, Copied)> {
        if self.loaded.as_ref().is_none_or(|l| l.copies.is_empty()) {
            return Vec::new();
        }
        let of = |t: &TagEntry| self.copied(t.id).map(|c| (t.id, c));
        self.tags().iter().filter_map(of).collect()
    }

    /// A package makes `id` now: no undo takes it away.
    pub(crate) fn copy_filed(&mut self, id: TagId) {
        if let Some(c) = self.loaded.as_mut().and_then(|l| l.copies.get_mut(&id)) {
            c.filed = true;
        }
        for step in self.undo.iter_mut().chain(&mut self.redo) {
            // The names in a tag made of a file are its own to keep.
            if step.made.iter().any(|(t, c)| t.id == id && c.like == id) {
                step.strings.clear();
            }
            step.made.retain(|(t, _)| t.id != id);
        }
    }

    /// Why a field of `tag` may not name `to`: the map file it is written to
    /// does not hold a copy.
    pub(crate) fn naming_refusal(&self, tag: TagId, to: TagId) -> Option<String> {
        let to = self.copied(to).and_then(|_| self.tag(to))?;
        self.copied(tag).is_none().then(|| {
            format!("{} is made by the package, so a tag of the level can't name it: put it on the level instead", to.name)
        })
    }
}

impl Loaded {
    /// `address` is in a copy, which has its own place like any tag.
    pub(super) fn in_copy(&self, address: u32) -> bool {
        address >= self.ext_base
            && self.copies.keys().any(|id| {
                let t = &self.tags[self.by_id[id]];
                address.checked_sub(t.address).is_some_and(|o| o < t.size)
            })
    }

    pub(super) fn add_copy(&mut self, (entry, copied): (TagEntry, Copied)) {
        self.by_id.insert(entry.id, self.tags.len());
        self.copies.insert(entry.id, copied);
        self.tags.push(entry);
    }

    /// Take a copy out, for the undo that made it. Its bytes stay where they
    /// are, for the redo.
    pub(super) fn drop_copy(&mut self, id: TagId) {
        self.copies.remove(&id);
        if let Some(at) = self.by_id.remove(&id) {
            self.tags.remove(at);
            for (n, t) in self.tags.iter().enumerate().skip(at) {
                self.by_id.insert(t.id, n);
            }
        }
    }
}

/// Whether `step` writes in a tag of `made`.
pub(super) fn writes_in(made: &[(TagEntry, Copied)], step: &Step) -> bool {
    made.iter().any(|(t, _)| {
        step.tag == Some(t.id) || step.writes.iter().any(|((_, a), _, _)| a.checked_sub(t.address).is_some_and(|o| o < t.size))
    })
}
