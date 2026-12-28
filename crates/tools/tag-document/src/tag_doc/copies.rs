//! A tag of the document that the map does not hold: a copy of one it does,
//! which a package's build adds (a `new` patch,
//! docs/tools/workspace/tag-workspace.md, "New from this and Bring into").
//!
//! The copy is laid in one piece, its lists and data with it, in the room
//! past the end of the metadata that grown lists take. It is read and edited
//! like any other tag, and what is done to it touches nothing of the tag it
//! came from. The writer of a map file writes no address there: a build over
//! the file adds the tag after it. So only another copy may name it, and a
//! level's structure, whose reference the build writes over
//! (`workspace::structure_edit`).
use super::*;

/// What a copy is a copy of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Copied {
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
    pub fn copy_tag(&mut self, like: TagId, id: TagId, path: &str, filed: bool) -> Result<(), String> {
        let step = self.put_copy(like, id, path, filed)?;
        self.push_step(id, step);
        Ok(())
    }

    /// Put the copy of `like` a package was just given in the open document,
    /// as opening the map again would. It is the package's, so there is no
    /// step to undo here, and what is not saved stays as it is.
    pub fn copy_packaged(&mut self, like: TagId, id: TagId, path: &str) -> Result<(), String> {
        self.put_copy(like, id, path, true).map(drop)
    }

    /// Lay the copy and list it: the step that made it.
    fn put_copy(&mut self, like: TagId, id: TagId, path: &str, filed: bool) -> Result<Step, String> {
        if let Some(why) = self.copying_refusal(like) {
            return Err(why);
        }
        let from = self.tag(like).ok_or("no such tag")?.clone();
        if self.tag(id).is_some() {
            return Err(format!("{:#010x} is a tag already", id.0));
        }
        if self.tags().iter().any(|t| t.group == from.group && t.name.eq_ignore_ascii_case(path)) {
            return Err(format!("there is a tag {path} already"));
        }
        let (base, bytes) = self.lay_copy(like)?;
        let size = bytes.len() as u32;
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
        self.sealed = true;
        self.rev += 1;
        self.shape_rev += 1;
        Ok(step)
    }

    /// Why `like` can't be copied.
    pub fn copying_refusal(&self, like: TagId) -> Option<String> {
        let Some(from) = self.tag(like) else { return Some("no such tag".into()) };
        if let Access::Read(why) | Access::None(why) = &from.access {
            return Some(format!("{}: {why}", from.name));
        }
        if from.bsp.is_some() {
            return Some(format!("{} is part of the level's structure", from.name));
        }
        self.layout(like).is_none().then(|| format!("{}: {NO_LAYOUT}", from.name))
    }

    /// The bytes of a copy of `like`, and the address the first would have.
    fn lay_copy(&self, like: TagId) -> Result<(u32, Vec<u8>), String> {
        let from = self.tag(like).ok_or("no such tag")?;
        let layout = self.layout(like).ok_or(NO_LAYOUT)?;
        let l = self.loaded.as_ref().ok_or("no level is open")?;
        let base = (u64::from(l.ext_base) + l.ext.len() as u64).next_multiple_of(16);
        let base = u32::try_from(base).map_err(|_| "no address room left")?;
        let mut lay = Lay { doc: self, from: like, base, bytes: Vec::new() };
        lay.put(from.address, 1, layout.size)?;
        lay.follow(0, layout)?;
        let fits = u32::try_from(lay.bytes.len()).ok().and_then(|n| base.checked_add(n));
        fits.ok_or("no address room left")?;
        Ok((base, lay.bytes))
    }

    /// How many bytes of tag memory a copy of `like` takes.
    pub fn copy_size(&self, like: TagId) -> Result<u32, String> {
        self.lay_copy(like).map(|(_, bytes)| bytes.len() as u32)
    }

    /// The bytes of tag memory the copies a build is still to add take.
    pub fn copies_size(&self) -> u32 {
        self.copies().iter().filter_map(|(id, _)| self.tag(*id)).map(|t| t.size.next_multiple_of(16)).sum()
    }

    /// Take the copies `ids` out of the document, which nothing in it names
    /// any more. One undo step, of the first of them.
    pub fn drop_copies(&mut self, ids: &[TagId]) -> Result<(), String> {
        let gone: Vec<_> = ids.iter().filter_map(|id| Some((self.tag(*id)?.clone(), self.copied(*id)?))).collect();
        let Some((first, _)) = gone.first() else { return Ok(()) };
        if let Some((t, _)) = gone.iter().find(|(t, _)| self.brought_as(t.id).is_some()) {
            return Err(format!("{} is made of a file, not a copy", t.name));
        }
        let (tag, label) = (first.id, format!("drop {}", first.name));
        let step = Step { label, shape: true, gone, ..Step::default() };
        self.changed_tag_step(tag, &step);
        let l = self.loaded.as_mut().ok_or("no level is open")?;
        step.gone.iter().for_each(|gone| l.take_out(gone));
        self.push_step(tag, step);
        self.sealed = true;
        self.rev += 1;
        self.shape_rev += 1;
        Ok(())
    }

    /// The copies a package makes that were taken out of the document since:
    /// the next Save takes them out of the package.
    pub fn taken_out(&self) -> Vec<String> {
        let names = self.loaded.iter().flat_map(|l| l.taken_out.values());
        names.map(|(group, path)| format!("{}:{path}", tags::defs::fourcc_text(*group))).collect()
    }

    /// `bytes`, the changed ones of `region`, without those that name a
    /// copy: a map file is written before a build adds it, and that build
    /// names it (`App::structure_lines`).
    pub(super) fn without_copies(&self, region: Region, mut bytes: BTreeMap<u32, u8>) -> BTreeMap<u32, u8> {
        let Some(l) = self.loaded.as_ref().filter(|l| !l.copies.is_empty()) else { return bytes };
        let words: std::collections::BTreeSet<u32> = bytes.keys().map(|a| a & !3).collect();
        for at in words {
            let read = |a: u32| {
                let changed = l.overlay.get(&region).and_then(|o| o.get(&a).copied());
                changed.or_else(|| l.src_range(region, a, 1).map(|b| b[0]))
            };
            let word: Option<Vec<u8>> = (at..at + 4).map(read).collect();
            if word.is_some_and(|w| l.copies.contains_key(&TagId(u32_at(&w)))) {
                (at..at + 4).for_each(|a| drop(bytes.remove(&a)));
            }
        }
        bytes
    }

    /// Stands for the copies as they are, and 0 with none: whether what a
    /// build adds to a map's file is what it was at the last save.
    pub fn copies_key(&self) -> u64 {
        let copies = self.copies();
        let Some(l) = self.loaded.as_ref().filter(|_| !copies.is_empty()) else { return 0 };
        let mut h = content_hash::Hasher::default();
        for (id, _) in &copies {
            h.update(&id.0.to_le_bytes());
            h.update(self.tag(*id).map_or(&[][..], |t| t.name.as_bytes()));
        }
        h.update(&l.ext);
        let edited = l.overlay.get(&Region::Metadata).into_iter().flat_map(|o| o.range(l.ext_base..));
        for (at, byte) in edited {
            h.update(&at.to_le_bytes());
            h.update(&[*byte]);
        }
        // What the structure names.
        for region in l.overlay.keys().filter(|r| **r != Region::Metadata) {
            for (at, byte) in l.disc_diff(*region) {
                h.update(&at.to_le_bytes());
                h.update(&[byte]);
            }
        }
        let bytes = h.finish().0;
        u64::from_le_bytes(bytes[..8].try_into().expect("eight bytes")).max(1)
    }

    /// Make the edits of the copy just made the bytes it starts from: a
    /// package before its own has them.
    pub fn copy_base(&mut self, id: TagId) {
        let Some(at) = self.tag(id).map(|t| t.address) else { return };
        self.settle_tag(id);
        // The room from there on is its own: nothing took any since.
        if let Some(disc) = self.loaded.as_mut().and_then(|l| l.disc.get_mut(&Region::Metadata)) {
            drop(disc.split_off(&at));
        }
    }

    /// An id for a copy in a document with no level to give it one.
    pub fn copy_id(&self) -> TagId {
        (0u32..)
            .map(|n| TagId(0xffff_0000 | n))
            .find(|id| self.tag(*id).is_none())
            .expect("a map has under 65535 tags")
    }

    /// What `id` is a copy of; `None` for a tag of the map.
    pub fn copied(&self, id: TagId) -> Option<Copied> {
        self.loaded.as_ref()?.copies.get(&id).copied()
    }

    /// The map's own tag that `id` is, or is a copy of, or the tag a mesh
    /// file made it.
    pub fn root_like(&self, id: TagId) -> TagId {
        let mut at = id;
        while let Some(c) = self.copied(at).filter(|c| c.like != at) {
            at = c.like;
        }
        at
    }

    /// Whether `name` (`<group>:<path>`) is one of the document's copies.
    pub fn is_copy_named(&self, name: &str) -> bool {
        let named = |id: &TagId| self.tag(*id).is_some_and(|t| {
            name.split_once(':').is_some_and(|(group, path)| tags::defs::fourcc_text(t.group) == group && t.name.eq_ignore_ascii_case(path))
        });
        self.loaded.as_ref().is_some_and(|l| l.copies.keys().any(named))
    }

    /// The document's copies, in the order they were made.
    pub fn copies(&self) -> Vec<(TagId, Copied)> {
        if self.loaded.as_ref().is_none_or(|l| l.copies.is_empty()) {
            return Vec::new();
        }
        let of = |t: &TagEntry| self.copied(t.id).map(|c| (t.id, c));
        self.tags().iter().filter_map(of).collect()
    }

    /// A package makes `id` now: no undo takes it away.
    pub fn copy_filed(&mut self, id: TagId) {
        if let Some(c) = self.loaded.as_mut().and_then(|l| l.copies.get_mut(&id)) {
            c.filed = true;
        }
        for step in self.undo.iter_mut().chain(&mut self.redo) {
            if step.brought.is_some() {
                continue;
            }
            // The names in a tag made of a file are its own to keep.
            if step.made.iter().any(|(t, c)| t.id == id && c.like == id) {
                step.strings.clear();
            }
            step.made.retain(|(t, _)| t.id != id);
        }
    }

    /// Why a field of `tag` may not name `to`: the map file it is written to
    /// does not hold a copy.
    pub fn naming_refusal(&self, tag: TagId, to: TagId) -> Option<String> {
        let to = self.copied(to).and_then(|_| self.tag(to))?;
        let structure = self.tag(tag).is_some_and(|t| t.group.0 == *b"sbsp");
        (self.copied(tag).is_none() && !structure).then(|| {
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

    /// Take out a copy that is dropped ([`TagDoc::drop_copies`]).
    pub(super) fn take_out(&mut self, (entry, copied): &(TagEntry, Copied)) {
        self.drop_copy(entry.id);
        if copied.filed {
            self.taken_out.insert(entry.id, (entry.group, entry.name.clone()));
        }
    }

    /// Put back one that was, for the undo of that.
    pub(super) fn bring_back(&mut self, gone: (TagEntry, Copied)) {
        self.taken_out.remove(&gone.0.id);
        self.add_copy(gone);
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
