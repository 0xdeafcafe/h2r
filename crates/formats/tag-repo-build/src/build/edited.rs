//! A retail map with an edit of its tags laid onto it
//! (docs/games/h1/asset-store.md, "Build on load"): [`onto_edited`], and
//! [`patch_pinned`], which writes an edit into a tag the map keeps where it
//! is.
use super::*;
use tags::repo::Tree;

/// A pinned tag the source changed: its tree as the plain source holds it
/// and as the edited source does.
pub struct PinnedEdit<'a> {
    pub key: &'a TagKey,
    pub before: &'a Tree,
    pub after: &'a Tree,
}

/// What [`patch_pinned`] did to one tag.
#[derive(Clone, Debug, Default)]
pub struct Patched {
    pub key: Option<TagKey>,
    /// Root fields of arrays written anew past the metadata (their offsets
    /// in the tag's root).
    pub arrays: Vec<u32>,
    /// Root words rewritten in place (tag references, string IDs).
    pub words: usize,
    /// Plain root bytes rewritten in place.
    pub bytes: usize,
    /// Bytes the new arrays take.
    pub appended: usize,
}

fn laid_len(f: &LaidField) -> usize {
    match f {
        LaidField::Block { .. } | LaidField::Data(_) => 8,
        LaidField::Ref(_) | LaidField::String(_) | LaidField::Raw(_) => 4,
        LaidField::Bsp(_) => 12,
    }
}

/// Apply each edit to its tag **in place**: a tag the retail map keeps
/// where it is (a pinned tag: the globals, the scenario, a lossy tag) keeps
/// every byte of the disc's, and only what the edit changed is written.
///
/// The edit is `before` against `after`, each laid out ([`lay`]); the tag's
/// root fields are compared one by one:
///
/// - **plain root bytes** that differ are copied;
/// - a **tag reference or string ID** that differs is written as the set's
///   datum or string ID;
/// - a **block or data field** that differs has its new array (from
///   `after`, with everything below it) written past the pinned
///   metadata ([`TagSet::append_pinned_blocks`]); the root's count and
///   address point at it, and the old array stays in the tag's bytes with
///   nothing pointing at it ([`map::build::GrownTag`]);
/// - a raw resource or BSP descriptor that differs is an error (no such
///   edit is made in place).
///
/// Everything the edit did not touch, including the blocks the tree holds
/// with losses, stays the disc's bytes. A tag the set does not hold as
/// pinned, one with a shape change in its root, or one in a group that
/// needs a whole-tag pass (`bitm`, `jmad`) is an error naming it.
pub fn patch_pinned(
    set: &mut TagSet,
    src: &mut dyn TagSource,
    edits: &[PinnedEdit<'_>],
) -> Result<Vec<Patched>> {
    let ids = ids_of(set);
    let mut out = Vec::new();
    for e in edits {
        out.push(patch_one(set, src, &ids, e)?);
    }
    Ok(out)
}

fn ids_of(set: &TagSet) -> HashMap<TagKey, TagId> {
    set.slots
        .iter()
        .filter_map(|s| {
            let t = s.tag.as_ref()?;
            Some((TagKey::new(t.group, s.name.clone().unwrap_or_default()), t.id))
        })
        .collect()
}

enum Word {
    Datum(u32),
    String(String),
}

struct Array {
    at: u32,
    count: u32,
    data: bool,
    child: Option<Block>,
    old: Option<(u32, u32)>,
}

fn patch_one(
    set: &mut TagSet,
    src: &mut dyn TagSource,
    ids: &HashMap<TagKey, TagId>,
    e: &PinnedEdit<'_>,
) -> Result<Patched> {
    let key = e.key;
    let bad = |why: &str| Error::Invalid(format!("{key}: {why}"));
    if [b"bitm", b"jmad"].contains(&&key.group.0) {
        return Err(bad("a tag of this group is laid out whole, not patched in place"));
    }
    let id = *ids.get(key).ok_or_else(|| bad("not in the set"))?;
    let original = match set.tag(id).map(|t| &t.payload) {
        Some(TagPayload::Pinned { bytes, .. }) => bytes.clone(),
        _ => return Err(bad("is not a pinned tag")),
    };
    let before = lay(key, e.before)?;
    let after = lay(key, e.after)?;
    let len = after.bytes.len();
    if before.bytes.len() != len || original.len() < len {
        return Err(bad("its root changed size"));
    }
    let word = |b: &[u8], o: usize| u32::from_le_bytes(b[o..o + 4].try_into().expect("4"));
    let fb: std::collections::BTreeMap<u32, &LaidField> =
        before.fields.iter().map(|(o, f)| (*o, f)).collect();
    let fa: std::collections::BTreeMap<u32, &LaidField> =
        after.fields.iter().map(|(o, f)| (*o, f)).collect();
    let mut covered = vec![false; len];
    for (o, f) in fb.iter().chain(fa.iter()) {
        let end = *o as usize + laid_len(f);
        if end > len {
            return Err(bad("a root field runs past the root"));
        }
        covered[*o as usize..end].fill(true);
    }
    let mut report = Patched {
        key: Some(key.clone()),
        ..Patched::default()
    };
    let mut writes: Vec<(usize, u8)> = Vec::new();
    for i in 0..len {
        if !covered[i] && before.bytes[i] != after.bytes[i] {
            writes.push((i, after.bytes[i]));
            report.bytes += 1;
        }
    }
    let mut arrays: Vec<Array> = Vec::new();
    let mut words: Vec<(usize, Word)> = Vec::new();
    {
        let mut cx = Ctx {
            ids,
            set: &mut *set,
            src: &mut *src,
            raw_ids: HashMap::new(),
            sections: HashMap::new(),
            report: BuildReport::default(),
            in_prefix: HashMap::new(),
            low_detail: None,
        };
        let offsets: std::collections::BTreeSet<u32> =
            fb.keys().chain(fa.keys()).copied().collect();
        for o in offsets {
            let (b, a) = (fb.get(&o).copied(), fa.get(&o).copied());
            if b == a {
                continue;
            }
            let at = o as usize;
            let shape = |f: Option<&LaidField>| match f {
                Some(LaidField::Block { .. }) => 1,
                Some(LaidField::Data(_)) => 2,
                Some(LaidField::Ref(_)) => 3,
                Some(LaidField::String(_)) => 4,
                Some(LaidField::Raw(_)) | Some(LaidField::Bsp(_)) => 5,
                None => 0,
            };
            let (sb, sa) = (shape(b), shape(a));
            if sb == 5 || sa == 5 {
                return Err(bad(&format!(
                    "a raw resource or BSP descriptor at +{o:#x} differs, which is not patched in place"
                )));
            }
            let kind = if sa != 0 { sa } else { sb };
            if sb != 0 && sa != 0 && sb != sa {
                return Err(bad(&format!("the field at +{o:#x} changed kind")));
            }
            match kind {
                1 | 2 => {
                    let (old_count, old_addr) = (word(&original, at), word(&original, at + 4));
                    let old_size = match b {
                        Some(LaidField::Block { child, .. }) | Some(LaidField::Data(child)) => {
                            child.bytes.len() as u32
                        }
                        _ => 0,
                    };
                    let old = (old_addr != 0 && old_size != 0 && old_count != 0)
                        .then_some((old_addr, old_size));
                    let (count, child) = match a {
                        Some(LaidField::Block { count, child }) => {
                            (*count, Some(cx.resolve(key, child)?))
                        }
                        Some(LaidField::Data(child)) => {
                            (child.bytes.len() as u32, Some(cx.resolve(key, child)?))
                        }
                        _ => {
                            let c = word(&after.bytes, at);
                            if c != 0 {
                                return Err(bad(&format!(
                                    "the array at +{o:#x} holds {c} elements the store left empty"
                                )));
                            }
                            (0, None)
                        }
                    };
                    arrays.push(Array {
                        at: o,
                        count,
                        data: kind == 2,
                        child,
                        old,
                    });
                }
                3 => {
                    let v = match a {
                        Some(LaidField::Ref(k)) => ids.get(k).map_or(u32::MAX, |i| i.0),
                        _ => word(&after.bytes, at),
                    };
                    words.push((at, Word::Datum(v)));
                }
                _ => {
                    let w = match a {
                        Some(LaidField::String(s)) => Word::String(s.clone()),
                        _ => Word::Datum(word(&after.bytes, at)),
                    };
                    words.push((at, w));
                }
            }
        }
    }
    // The globals' damage table is laid out in string-ID order, as a whole
    // globals tag is (`sort_damage_table`).
    if key.group.0 == *b"matg" {
        for a in arrays.iter_mut().filter(|a| a.at == DAMAGE_TABLE && !a.data) {
            if let Some(child) = a.child.take() {
                let mut shell = Block::new(vec![0; DAMAGE_TABLE as usize + 8]);
                shell.block(DAMAGE_TABLE, a.count, child);
                sort_damage_table(&mut shell);
                a.child = shell.fixups.into_iter().find_map(|f| match f.kind {
                    FixupKind::Block { child, .. } => Some(child),
                    _ => None,
                });
            }
        }
    }
    let mut resolved: Vec<(usize, u32)> = Vec::new();
    for (at, w) in words {
        let v = match w {
            Word::Datum(v) => v,
            Word::String(s) => set.intern(&s)?,
        };
        resolved.push((at, v));
    }
    let blocks: Vec<Block> = arrays.iter().filter_map(|a| a.child.clone()).collect();
    let before_regions = set.pinned.as_ref().map_or(0, |p| p.unowned.len());
    let placed = if blocks.is_empty() {
        Vec::new()
    } else {
        set.append_pinned_blocks(&blocks)?
    };
    let region = set
        .pinned
        .as_ref()
        .filter(|p| p.unowned.len() > before_regions)
        .and_then(|p| p.unowned.last().map(|(a, _)| *a));
    let mut placed = placed.into_iter();
    let mut replaced = Vec::new();
    {
        let Some(TagPayload::Pinned { bytes, .. }) = set.tag_mut(id).map(|t| &mut t.payload)
        else {
            return Err(bad("is not a pinned tag"));
        };
        for (i, v) in writes {
            bytes[i] = v;
        }
        for (at, v) in &resolved {
            bytes[*at..*at + 4].copy_from_slice(&v.to_le_bytes());
            report.words += 1;
        }
        for a in &arrays {
            let (address, size) = match &a.child {
                Some(_) => placed.next().ok_or_else(|| bad("an array was not placed"))?,
                None => (0, 0),
            };
            let at = a.at as usize;
            // A block's first word is its element count; a data
            // reference's is its byte length.
            let first = if a.data {
                a.child.as_ref().map_or(0, |c| c.bytes.len() as u32)
            } else {
                a.count
            };
            bytes[at..at + 4].copy_from_slice(&first.to_le_bytes());
            bytes[at + 4..at + 8].copy_from_slice(&address.to_le_bytes());
            report.arrays.push(a.at);
            report.appended += size;
            replaced.extend(a.old);
        }
    }
    if let Some(region) = region
        && let Some(p) = set.pinned.as_mut()
    {
        p.grown.push(map::build::GrownTag {
            tag: id,
            region,
            replaced,
        });
    }
    Ok(report)
}

/// What [`onto_edited`] did.
#[derive(Debug)]
pub struct EditedReport {
    /// The edited source's closure from the roots.
    pub closure: tags::repo::Closure,
    /// [`onto_retail_adding`]'s report.
    pub onto: OntoReport,
    /// Tags that changed and stayed pinned, patched in place.
    pub patched: Vec<Patched>,
    /// Tags the edit changed or added.
    pub changed: Vec<TagKey>,
}

/// A source that holds only `keys`, of `src`.
struct OnlyKeys<'a> {
    src: &'a mut dyn TagSource,
    keys: &'a std::collections::BTreeSet<TagKey>,
}

impl TagSource for OnlyKeys<'_> {
    fn keys(&self) -> Vec<TagKey> {
        self.keys.iter().cloned().collect()
    }
    fn read(&mut self, key: &TagKey) -> Result<Option<LooseTag>> {
        if self.keys.contains(key) {
            self.src.read(key)
        } else {
            Ok(None)
        }
    }
    fn raw(&mut self, raw: &RawRes) -> Result<Vec<u8>> {
        self.src.raw(raw)
    }
    fn groups(&self) -> Vec<map::TagGroup> {
        self.src.groups()
    }
    fn low_detail_region(&mut self, key: &TagKey) -> Result<Option<LowDetail>> {
        if self.keys.contains(key) {
            self.src.low_detail_region(key)
        } else {
            Ok(None)
        }
    }
}

/// The retail map `retail` with an edit of its tags laid onto it: `edited`
/// is `plain` with edits (swapped references, tags added); the map keeps
/// every byte of every tag the edit did not change.
///
/// 1. The closure of `roots` in `edited` ([`tags::repo::closure`]). A tag
///    it needs that no source holds and the map lacks is an error naming it.
/// 2. Each tag of the closure the map lacks is added. Each the map has is
///    compared with `plain`'s: one that differs is changed.
/// 3. [`onto_retail_adding`] with the changed and added tags: a changed
///    tag that can move and is held exactly is laid out from `edited`'s
///    tree; an added tag is laid out from its tree whatever losses it
///    lists (a converted tag's build-time sort is one), but a BSP-region
///    one is an error naming it. Only a tag the map itself holds lossily
///    is kept as the disc has it.
/// 4. A changed tag that stayed pinned (the globals, the scenario, a lossy
///    tag, a tag others point into) is patched in place
///    ([`patch_pinned`]): only the fields the edit changed are written.
///
/// A lossy tag the edit left alone is never read as a tree to build: it
/// stays the disc's bytes.
pub fn onto_edited<R: std::io::Read + std::io::Seek>(
    schema: &tags::schema::Schema,
    retail: map::Map<R>,
    plain: &mut dyn TagSource,
    edited: &mut dyn TagSource,
    roots: &[TagKey],
) -> Result<(TagSet, EditedReport)> {
    use std::collections::BTreeSet;
    let base: std::collections::HashSet<TagKey> = retail
        .tags()
        .iter()
        .map(|t| TagKey::new(t.group, t.name.clone().unwrap_or_default()))
        .collect();
    let closure = tags::repo::closure(edited, roots)?;
    let missing: Vec<String> = closure
        .missing
        .iter()
        .filter(|(to, _)| !base.contains(*to))
        .take(8)
        .map(|(k, from)| format!("{k} (named by {from})"))
        .collect();
    if !missing.is_empty() {
        return Err(Error::Invalid(format!(
            "tags missing from the repository and from the map: {}",
            missing.join(", ")
        )));
    }
    let mut keys: BTreeSet<TagKey> = BTreeSet::new();
    let mut add: Vec<TagKey> = Vec::new();
    let mut before: HashMap<TagKey, LooseTag> = HashMap::new();
    for t in &closure.tags {
        if !base.contains(&t.key) {
            add.push(t.key.clone());
            keys.insert(t.key.clone());
            continue;
        }
        match plain.read(&t.key)? {
            Some(p) if p == *t => {}
            Some(p) => {
                keys.insert(t.key.clone());
                before.insert(t.key.clone(), p);
            }
            None => {
                return Err(Error::Invalid(format!(
                    "{}: the map has it, the edited source reads it and the plain source does not",
                    t.key
                )));
            }
        }
    }
    let mut only = OnlyKeys {
        src: &mut *edited,
        keys: &keys,
    };
    let (mut set, onto) = onto_retail_adding_with(schema, retail, &mut only, &add, false)?;
    let after: HashMap<&TagKey, &LooseTag> = closure.tags.iter().map(|t| (&t.key, t)).collect();
    let mut edits = Vec::new();
    for (k, p) in &before {
        let pinned = set
            .find(k.group, &k.path)
            .and_then(|id| set.tag(id))
            .is_some_and(|t| matches!(t.payload, TagPayload::Pinned { .. }));
        if !pinned {
            continue;
        }
        let (Some(b), Some(a)) = (p.tree(), after.get(k).and_then(|t| t.tree())) else {
            return Err(Error::Invalid(format!(
                "{k}: a pinned tag the edit changed is an alias, which cannot be patched in place"
            )));
        };
        edits.push(PinnedEdit {
            key: k,
            before: b,
            after: a,
        });
    }
    edits.sort_by(|x, y| x.key.cmp(y.key));
    let patched = patch_pinned(&mut set, edited, &edits)?;
    let changed = keys.into_iter().collect();
    Ok((
        set,
        EditedReport {
            closure,
            onto,
            patched,
            changed,
        },
    ))
}
