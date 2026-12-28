//! A mesh file brought in as a model of the document
//! (docs/apps/studio/structure-import.md, "In Studio"): the tags it is made
//! of, which a package's build makes from the file again.
//!
//! What draws a model reads a map, so the open map is built once more with
//! the models in it, as an overlay over its file ([`BroughtMap`]), and what
//! is shown is read through that. The document lays the same tags past the
//! end of its metadata, as it does a copy ([`super::copies`]), under the ids
//! they have there: one id names one tag in both.
use std::collections::HashSet;

use content::patch::Overlay;
use map::build::{Block, FixupKind, RawId, RawRef, TagPayload, TagSet, string_id};

use super::copies::Copied;
use super::*;

/// A mesh file as a model.
#[derive(Clone, Debug)]
pub(crate) struct Brought {
    /// The path of its tags.
    pub path: String,
    /// The file, with how it is taken in it.
    pub glb: Arc<[u8]>,
    /// The tags it is made of.
    pub tags: Vec<(FourCC, String, TagId)>,
    /// The tags it borrows from the disc, with their ids in the preview.
    pub loaned: Vec<(FourCC, String, TagId)>,
}

impl Brought {
    /// The tag that is the model.
    pub(crate) fn model(&self) -> Option<TagId> {
        self.tags.iter().find(|(g, _, _)| g.0 == *b"hlmt").map(|(_, _, id)| *id)
    }

    pub(crate) fn vehicle(&self) -> Option<TagId> {
        self.tags.iter().find(|(g, _, _)| g.0 == *b"vehi").map(|(_, _, id)| *id)
    }

    /// The tag the bring patch is filed under.
    pub(crate) fn root(&self) -> Option<TagId> {
        self.vehicle().or_else(|| self.model())
    }

    pub(crate) fn all_tags(&self) -> impl Iterator<Item = &(FourCC, String, TagId)> {
        self.tags.iter().chain(&self.loaned)
    }
}

/// The open map with the models brought in built into it.
#[derive(Debug)]
pub(crate) struct BroughtMap {
    /// In the order they were built in, those undone with them: an id is
    /// by its place, and a redo has to find its tags again.
    pub models: Vec<Brought>,
    pub overlay: Arc<Overlay>,
}

/// The tags of one model laid end to end.
struct Lay<'a> {
    doc: &'a TagDoc,
    set: &'a TagSet,
    /// Where each raw resource of the set is in the map's file.
    raw: &'a [u32],
    base: u32,
    bytes: Vec<u8>,
    /// The strings the document lacks.
    strings: Vec<String>,
    /// Where each tag starts.
    roots: HashMap<TagId, u32>,
    /// Pointers into a tag, for when each has its place.
    later: Vec<(usize, TagId, u32)>,
}

impl Lay<'_> {
    fn string(&mut self, text: &str) -> Result<u32, String> {
        if let Some(have) = self.doc.string_id(text) {
            return Ok(have);
        }
        let k = self.strings.iter().position(|s| s == text).unwrap_or_else(|| {
            self.strings.push(text.to_owned());
            self.strings.len() - 1
        });
        let l = self.doc.loaded.as_ref().ok_or("no scenario is open")?;
        string_id(l.strings.len() + l.new_strings.len() + k, text).map_err(|e| e.to_string())
    }

    /// Lay `block` and all it points to: its address.
    fn put(&mut self, block: &Block) -> Result<u32, String> {
        const FULL: &str = "no address room left";
        let align = block.align.max(if block.phase == 0 { 16 } else { 1 });
        let end = u64::from(self.base) + self.bytes.len() as u64;
        let pad = (u64::from(align) + u64::from(block.phase) - end % u64::from(align)) % u64::from(align);
        self.bytes.resize(self.bytes.len() + pad as usize, 0);
        let at = self.bytes.len();
        let address = u32::try_from(end + pad).map_err(|_| FULL)?;
        address.checked_add(u32::try_from(block.bytes.len()).map_err(|_| FULL)?).ok_or(FULL)?;
        self.bytes.extend_from_slice(&block.bytes);
        for f in &block.fixups {
            let slot = at + f.offset as usize;
            let (first, second) = match &f.kind {
                FixupKind::Block { count: 0, .. } => (0, Some(0)),
                FixupKind::Block { count, child } => (*count, Some(self.put(child)?)),
                FixupKind::Data(child) if child.bytes.is_empty() => (0, Some(0)),
                FixupKind::Data(child) => (child.bytes.len() as u32, Some(self.put(child)?)),
                FixupKind::Pointer(child) => (self.put(child)?, None),
                FixupKind::TagRef(TagId::NULL) => (u32::MAX, Some(u32::MAX)),
                FixupKind::TagRef(id) => {
                    let group = self.set.tag(*id).ok_or("it names a tag the map does not have")?.group;
                    (group.as_u32(), Some(id.0))
                }
                FixupKind::TagId(id) => (id.0, None),
                FixupKind::StringId(text) => (self.string(text)?, None),
                FixupKind::Raw(RawRef::Null) => (u32::MAX, None),
                FixupKind::Raw(RawRef::Local(RawId(i))) => (*self.raw.get(*i).ok_or("one of its resources has no place")?, None),
                FixupKind::Raw(RawRef::External { file, offset }) => (map::RawPointer { file: *file, offset: *offset }.encode(), None),
                FixupKind::TagOffset { count, tag, offset } => {
                    self.later.push((slot + 4, *tag, *offset));
                    (*count, Some(0))
                }
                FixupKind::Bsp { .. } => return Err("it names a level's structure".into()),
            };
            for (at, word) in [(slot, Some(first)), (slot + 4, second)] {
                if let Some(word) = word {
                    self.bytes.get_mut(at..at + 4).ok_or("a field is past the end of its block")?.copy_from_slice(&word.to_le_bytes());
                }
            }
        }
        Ok(address)
    }

    /// Lay the tag `id`: its address and size.
    fn tag(&mut self, id: TagId) -> Result<(u32, u32), String> {
        let Some(TagPayload::Built(root)) = self.set.tag(id).map(|t| &t.payload) else {
            return Err("one of its tags was not built".into());
        };
        let address = self.put(root)?;
        self.roots.insert(id, address);
        let end = u64::from(self.base) + self.bytes.len() as u64;
        Ok((address, (end - u64::from(address)) as u32))
    }

    /// Point what waited at the place it names.
    fn settle(&mut self) -> Result<(), String> {
        for (at, tag, offset) in std::mem::take(&mut self.later) {
            let root = self.roots.get(&tag).copied().or_else(|| self.doc.tag(tag).map(|t| t.address));
            let to = root.ok_or("it points into a tag the map does not have")? + offset;
            self.bytes[at..at + 4].copy_from_slice(&to.to_le_bytes());
        }
        Ok(())
    }
}

impl TagDoc {
    /// The open map with the models brought in built into it; `None` with
    /// none, when the map is its file.
    pub(crate) fn brought(&self) -> Option<&Arc<BroughtMap>> {
        self.loaded.as_ref()?.brought.as_ref()
    }

    pub(crate) fn brought_reserved(&self) -> usize {
        self.brought().into_iter()
            .chain(self.redo.iter().flat_map(|step| step.brought_append.iter()))
            .flat_map(|map| &map.models)
            .flat_map(Brought::all_tags)
            .map(|(_, _, id)| id.index() + 1)
            .max().unwrap_or_default()
    }

    /// The model `id` is one of the tags of, when it was brought in.
    pub(crate) fn brought_as(&self, id: TagId) -> Option<&Brought> {
        self.copied(id).filter(|c| c.like == id)?;
        self.brought()?.models.iter().find(|m| m.all_tags().any(|(_, _, t)| *t == id))
    }

    /// Put the tags of `map`'s models from `first` on in the document, as
    /// `set` holds them, with its raw resources at `raw`. One undo step;
    /// `map` stays when it is undone, for the redo. With `filed` a package
    /// makes them, and there is no step.
    pub(crate) fn lay_brought(&mut self, map: BroughtMap, set: &TagSet, raw: &[u32], first: usize, filed: bool) -> Result<(), String> {
        self.lay_brought_models(map, set, raw, first, filed, None)
    }

    pub(crate) fn replace_brought(&mut self, map: BroughtMap, set: &TagSet, raw: &[u32], index: usize) -> Result<(), String> {
        let before = self.brought().cloned().ok_or("There is no vehicle to replace")?;
        self.lay_brought_models(map, set, raw, index, false, Some(before))
    }

    fn lay_brought_models(
        &mut self,
        map: BroughtMap,
        set: &TagSet,
        raw: &[u32],
        first: usize,
        filed: bool,
        before: Option<Arc<BroughtMap>>,
    ) -> Result<(), String> {
        let end = if before.is_some() { first + 1 } else { map.models.len() };
        let models = map.models.get(first..end).filter(|m| !m.is_empty()).ok_or("there is no model to bring in")?;
        let id = models[0].root().ok_or("it has no model")?;
        let verb = if models[0].vehicle().is_some() { "compile" } else { "bring in" };
        let label = format!("{verb} {}", models[0].path);
        let replaced: Vec<_> = before.iter().flat_map(|m| {
            let old = &m.models[first];
            old.tags.iter().chain(old.loaned.iter().filter(|(_, _, id)| {
                !map.models.iter().any(|m| m.all_tags().any(|(_, _, kept)| kept == id))
            }))
        }).filter_map(|(_, _, id)| Some((self.tag(*id)?.clone(), self.copied(*id)?))).collect();
        let goes = |id| replaced.iter().any(|(t, _)| t.id == id);
        let mut tags: Vec<_> = models.iter().flat_map(|m| m.tags.iter().map(|tag| (tag, false))).collect();
        let mut loans = HashSet::new();
        for loan @ (group, name, id) in models.iter().flat_map(|m| &m.loaned) {
            if loans.insert(*id) && !self.tag(*id).is_some_and(|t| t.group == *group && t.name.eq_ignore_ascii_case(name)) {
                tags.push((loan, true));
            }
        }
        for ((group, name, id), _) in &tags {
            if self.tag(*id).is_some_and(|t| !goes(t.id))
                || self.tags().iter().any(|t| !goes(t.id) && t.group == *group && t.name.eq_ignore_ascii_case(name))
            {
                return Err(format!("there is a tag {name} already"));
            }
        }
        let l = self.loaded.as_ref().ok_or("no scenario is open")?;
        let base = (u64::from(l.ext_base) + l.ext.len() as u64).next_multiple_of(16);
        let base = u32::try_from(base).map_err(|_| "no address room left")?;
        let mut lay = Lay { doc: self, set, raw, base, bytes: Vec::new(), strings: Vec::new(), roots: HashMap::new(), later: Vec::new() };
        let mut made = Vec::new();
        for ((group, name, id), loaned) in tags {
            let (address, size) = lay.tag(*id).map_err(|why| format!("{name}: {why}"))?;
            let entry = TagEntry {
                id: *id,
                group: *group,
                name: name.clone(),
                address,
                size,
                access: if loaned { Access::Read("This vehicle borrows the tag from the disc.") } else { access_of(self.registry, *group, TagFormat::Halo2, size) },
                bsp: None,
                elsewhere: None,
                format: TagFormat::Halo2,
            };
            made.push((entry, Copied { like: *id, filed }));
        }
        lay.settle()?;
        let (bytes, strings) = (lay.bytes, lay.strings);
        let l = self.loaded.as_mut().expect("open");
        l.ext.resize((base - l.ext_base) as usize, 0);
        l.ext.extend(bytes);
        l.new_strings.extend(strings.iter().cloned());
        for (old, _) in &replaced {
            l.drop_copy(old.id);
        }
        for m in &made {
            l.add_copy(m.clone());
        }
        let map = Arc::new(map);
        l.brought = Some(map.clone());
        if !filed {
            let brought_append = before.is_none().then(|| map.clone());
            let step = Step {
                label, shape: true, made, gone: replaced, strings, brought_append,
                brought: before.map(|before| (before, map)), ..Step::default()
            };
            self.changed_tag_step(id, &step);
            self.push_step(id, step);
        }
        self.sealed = true;
        self.rev += 1;
        self.shape_rev += 1;
        Ok(())
    }
}
