//! A tag of the shown map as one whole value, and back
//! (docs/apps/studio/agent-api/agent-api-methods-assets.md, "Effects and
//! shaders as documents").
//!
//! The effect and shader documents (`effect-edit`, `shader-edit`) take a
//! [`LooseTag`] and give one back. [`loose`] reads one through the tag's
//! definition with the draft's edits in it, and [`write`] makes the draft
//! equal to one: it writes the fields that differ and nothing else, so an
//! edit saves, undoes and shows in the tag form as any field edit does.

use map::build::Block;
use map::{FourCC, TagId};
use tags::defs::{self, Defs, FieldDef, Kind, Record, Str, StructDef, Target, Val};
use tags::registry::Layout;
use tags::repo::{Body, LooseTag, Region, TagKey};

use super::{App, BlockOp, TagDoc, TagWrite, tag_api};

/// One data or block reference of the tag: where the pair is, where it
/// points and how many bytes may be there.
struct Span {
    pair: u32,
    at: u32,
    len: u32,
}

fn definition(group: FourCC) -> Result<&'static StructDef, String> {
    Defs::builtin()
        .group(group)
        .ok_or_else(|| format!("there is no definition of the group {group}"))
}

/// The name a reference to `id` has in a loose tag: the tag's group and
/// path, or its number for one the map lacks or has twice under one name.
fn key_of(doc: &TagDoc, group: u32, id: TagId) -> TagKey {
    let number = |group| TagKey::new(group, format!("{:#010x}", id.0));
    let Some(t) = doc.tag(id) else {
        return number(FourCC::from_u32(group));
    };
    if tag_api::find_tag(doc, &label(t.group, &t.name)) == Some(id) {
        TagKey::new(t.group, t.name.clone())
    } else {
        number(t.group)
    }
}

fn label(group: FourCC, path: &str) -> String {
    format!("{}:{path}", defs::fourcc_text(group))
}

/// The tag a loose tag's reference names in this map.
fn id_of(doc: &TagDoc, target: &Target) -> Result<u32, String> {
    let key = match target {
        Target::Null => return Ok(u32::MAX),
        Target::Id(id) => return Ok(id.0),
        Target::Key(key) => key,
    };
    let name = label(key.group, &key.path);
    if let Some(id) = tag_api::find_tag(doc, &name) {
        return Ok(id.0);
    }
    let number = key.path.strip_prefix("0x").filter(|n| n.len() == 8);
    number
        .and_then(|n| u32::from_str_radix(n, 16).ok())
        .ok_or_else(|| format!("this map has no {name}: bring the tag into the map first"))
}

/// Which state of a tag is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    /// With the draft's edits.
    Now,
    /// As it is saved.
    Saved,
    /// As the disc has it, under what the packages change.
    Disc,
}

impl State {
    fn read(self, doc: &TagDoc, tag: TagId, address: u32, len: u32) -> Option<Vec<u8>> {
        match self {
            Self::Now => doc.read(tag, address, len),
            Self::Saved => doc.read_source(tag, address, len).map(<[u8]>::to_vec),
            Self::Disc => doc.read_disc(tag, address, len),
        }
    }
}

/// The tag `tag` through its definition, with the draft's edits. Names and
/// references read as text, as a loose tag has them.
fn record(doc: &TagDoc, tag: TagId) -> Result<(&'static StructDef, Record), String> {
    record_in(doc, tag, State::Now)
}

fn record_in(
    doc: &TagDoc,
    tag: TagId,
    state: State,
) -> Result<(&'static StructDef, Record), String> {
    let entry = doc.tag(tag).ok_or("no such tag")?;
    let def = definition(entry.group)?;
    let len = def.root_len(entry.format);
    let bytes = state
        .read(doc, tag, entry.address, len)
        .filter(|_| entry.address != 0)
        .ok_or_else(|| {
            format!(
                "{} has no data in this map",
                label(entry.group, &entry.name)
            )
        })?;
    let mut rec = defs::from_built(def, &Block::new(bytes)).map_err(|e| e.to_string())?;
    fill(doc, tag, state, def, &mut rec, "")?;
    Ok((def, rec))
}

/// Follows the lists of a record read from the map and names what it
/// refers to.
fn fill(
    doc: &TagDoc,
    tag: TagId,
    state: State,
    def: &StructDef,
    rec: &mut Record,
    path: &str,
) -> Result<(), String> {
    for (f, (name, v)) in def.fields.iter().zip(&mut rec.fields) {
        let here = || join(path, name);
        match (&f.kind, &mut *v) {
            (Kind::Struct(s), Val::Struct(r)) => fill(doc, tag, state, s, r, &here())?,
            (Kind::Block(child), Val::Unresolved { count, address }) => {
                let len = count.checked_mul(child.size);
                if *address == 0 {
                    // A count of nothing, which some tags have: it stays.
                    continue;
                }
                let Some(bytes) = len.and_then(|len| state.read(doc, tag, *address, len)) else {
                    return Err(format!("{}: the list is outside the tag's data", here()));
                };
                let mut rows = defs::from_built_array(child, &Block::new(bytes), *count)
                    .map_err(|e| e.to_string())?;
                for (i, r) in rows.iter_mut().enumerate() {
                    fill(doc, tag, state, child, r, &format!("{}[{i}]", here()))?;
                }
                *v = Val::Block(rows);
            }
            (Kind::Data { .. }, Val::Unresolved { count, address }) => {
                let bytes = state.read(doc, tag, *address, *count);
                *v =
                    Val::Data(bytes.ok_or_else(|| {
                        format!("{}: the data is outside the tag's data", here())
                    })?);
            }
            (_, Val::String(s)) => {
                if let Str::Index(w) = *s {
                    *s = if w == u32::MAX {
                        Str::Null
                    } else {
                        let text = doc.string(w).filter(|t| !t.is_empty());
                        Str::Text(
                            text.ok_or_else(|| {
                                format!("{}: the map has no name {w:#010x}", here())
                            })?
                            .to_owned(),
                        )
                    };
                }
            }
            (_, Val::Ref { group, target }) => {
                if let Target::Id(id) = *target {
                    // No tag has the number 0: a blank field reads as none.
                    *target = if id == defs::ZERO_DATUM {
                        Target::Null
                    } else {
                        Target::Key(key_of(doc, *group, id))
                    };
                }
            }
            (_, Val::Datum(target)) => {
                if let Target::Id(id) = *target
                    && id != defs::ZERO_DATUM
                {
                    *target = Target::Key(key_of(doc, u32::MAX, id));
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn join(path: &str, name: &str) -> String {
    if path.is_empty() {
        name.to_owned()
    } else {
        format!("{path}.{name}")
    }
}

/// The tag as the draft has it, as a loose tag.
pub(crate) fn loose(doc: &TagDoc, tag: TagId) -> Result<LooseTag, String> {
    loose_in(doc, tag, State::Now)
}

/// The tag as it is in `state`, as a loose tag.
pub(crate) fn loose_in(doc: &TagDoc, tag: TagId, state: State) -> Result<LooseTag, String> {
    let (def, rec) = record_in(doc, tag, state)?;
    let entry = doc.tag(tag).ok_or("no such tag")?;
    let key = TagKey::new(entry.group, entry.name.clone());
    defs::encode_as(def, key, &rec, Region::Metadata, entry.format).map_err(|e| e.to_string())
}

/// Makes the draft's `tag` equal to `want`, field by field. The caller
/// takes back what was written when this fails (`App::tag_step`).
pub(crate) fn write(doc: &mut TagDoc, tag: TagId, want: &LooseTag) -> Result<(), String> {
    if let Some(why) = doc.refusal(tag) {
        return Err(why.into());
    }
    if matches!(want.body, Body::Alias { .. }) {
        return Err(format!("{} has no data of its own", want.key));
    }
    let (def, have) = record(doc, tag)?;
    let want = defs::decode(def, want).map_err(|e| e.to_string())?;
    let entry = doc.tag(tag).ok_or("no such tag")?;
    let (root, end) = (entry.address, def.root_len(entry.format));
    let fields = def.fields.iter().zip(have.fields.iter().zip(&want.fields));
    if let Some((f, _)) = fields.filter(|(f, _)| f.offset >= end).find(|(_, ((_, old), (_, new)))| !defs::same(old, new)) {
        return Err(format!("{}: only a tag from another game has it", f.name));
    }
    let layout = Layout::from_definition(def);
    let at = Place {
        layout: &layout,
        element: root,
        offset: 0,
    };
    element(doc, tag, def, at, &have, &want, "")?;
    let (_, now) = record(doc, tag)?;
    match defs::diff(def, &want, &now).first() {
        None => Ok(()),
        Some(c) => Err(format!("{} reads back as {}, not {}", c.path, c.b, c.a)),
    }
}

/// A struct in the map: the element it is in, the element's layout (which
/// has the fields of embedded structs in line) and how far in it starts.
#[derive(Clone, Copy)]
struct Place<'a> {
    layout: &'a Layout,
    element: u32,
    offset: u32,
}

fn element(
    doc: &mut TagDoc,
    tag: TagId,
    def: &StructDef,
    at: Place,
    have: &Record,
    want: &Record,
    path: &str,
) -> Result<(), String> {
    for (f, ((name, old), (_, new))) in def.fields.iter().zip(have.fields.iter().zip(&want.fields))
    {
        if defs::same(old, new) {
            continue;
        }
        let here = join(path, name);
        let address = at.element + at.offset + f.offset;
        let put = |doc: &mut TagDoc, bytes: Vec<u8>| {
            doc.write(TagWrite {
                tag,
                address,
                bytes,
                label: here.clone(),
                merge: None,
            })
            .map_err(|e| format!("{here}: {e}"))
        };
        match (&f.kind, old, new) {
            (Kind::Struct(s), Val::Struct(old), Val::Struct(new)) => {
                let inner = Place {
                    offset: at.offset + f.offset,
                    ..at
                };
                element(doc, tag, s, inner, old, new, &here)?;
            }
            (Kind::Block(child), Val::Block(old), Val::Block(new)) => {
                list(doc, tag, child, at, f, old, new, &here)?;
            }
            (Kind::Data { .. }, Val::Data(_), Val::Data(new)) => {
                own_room(doc, tag, address, 1, &here)?;
                doc.resize_data(tag, at.element, at.layout, at.offset + f.offset, new, &here)
                    .map_err(|e| format!("{here}: {e}"))?;
            }
            (Kind::StringId, _, Val::String(Str::Text(text))) => {
                doc.set_string(tag, address, text, &here)
                    .map_err(|e| format!("{here}: {e}"))?;
            }
            (Kind::StringId, _, Val::String(Str::Null)) => put(doc, vec![0; 4])?,
            (Kind::TagRef { .. }, _, Val::Ref { group, target }) => {
                let id = id_of(doc, target).map_err(|e| format!("{here}: {e}"))?;
                put(doc, [group.to_le_bytes(), id.to_le_bytes()].concat())?;
            }
            (Kind::Datum { .. }, _, Val::Datum(target)) => {
                let id = id_of(doc, target).map_err(|e| format!("{here}: {e}"))?;
                put(doc, id.to_le_bytes().to_vec())?;
            }
            (Kind::Raw | Kind::RawSize { .. } | Kind::Bsp | Kind::NodeData, ..) => {
                return Err(format!("{here}: this can't be changed here"));
            }
            _ => {
                let bytes = want.bytes(name, f.kind.width() as usize);
                put(
                    doc,
                    bytes.ok_or_else(|| format!("{here}: it does not write as bytes"))?,
                )?;
            }
        }
    }
    Ok(())
}

/// Every data and block reference of the tag as the draft has it.
fn spans(doc: &TagDoc, tag: TagId) -> Vec<Span> {
    fn walk(doc: &TagDoc, tag: TagId, layout: &Layout, element: u32, out: &mut Vec<Span>) {
        use tags::registry::Kind;
        for f in &layout.fields {
            let (child, size) = match &f.kind {
                Kind::Block(child) => (Some(child), child.size),
                Kind::Data => (None, 1),
                _ => continue,
            };
            let pair = element + f.offset;
            let Some((n, at)) = doc.pair(tag, pair).filter(|p| p.0 != 0) else {
                continue;
            };
            let seen = child.is_some() && out.iter().any(|s| s.at == at);
            let len = doc.capacity(tag, pair).saturating_mul(size);
            out.push(Span { pair, at, len });
            if let Some(child) = child.filter(|c| !seen && doc.block(tag, pair, c).is_some()) {
                for i in 0..n {
                    walk(doc, tag, child, at + i * size, out);
                }
            }
        }
    }
    let mut out = Vec::new();
    if let Some((root, def)) = doc
        .tag(tag)
        .and_then(|t| Some((t.address, definition(t.group).ok()?)))
    {
        walk(doc, tag, &Layout::from_definition(def), root, &mut out);
    }
    out
}

/// Makes sure that what `pair` points at is this field's alone, before it
/// is changed. The cache keeps equal lists and data once, for several
/// fields of a tag or for several tags, so the field lets go of what it
/// shares and gets room of its own as it is written. True when it did.
fn own_room(
    doc: &mut TagDoc,
    tag: TagId,
    pair: u32,
    size: u32,
    path: &str,
) -> Result<bool, String> {
    let (n, at) = doc
        .pair(tag, pair)
        .ok_or_else(|| format!("{path}: it is outside the tag's data"))?;
    if n == 0 {
        return Ok(false);
    }
    let len = doc.capacity(tag, pair).saturating_mul(size);
    let shared = spans(doc, tag).iter().any(|s| {
        s.pair != pair && s.at < at.saturating_add(len) && at < s.at.saturating_add(s.len)
    });
    let used = n.saturating_mul(size);
    if !shared && doc.write_refusal(tag, at, used, false).is_none() {
        return Ok(false);
    }
    doc.write(TagWrite {
        tag,
        address: pair,
        bytes: vec![0; 8],
        label: path.to_owned(),
        merge: None,
    })
    .map_err(|e| format!("{path}: {e}"))?;
    Ok(true)
}

/// Makes the list at `f` hold `want`: entries that stay the same keep
/// their place in the file, and the rest are written over, added or taken
/// out.
#[allow(clippy::too_many_arguments)]
fn list(
    doc: &mut TagDoc,
    tag: TagId,
    child: &StructDef,
    at: Place,
    f: &FieldDef,
    have: &[Record],
    want: &[Record],
    path: &str,
) -> Result<(), String> {
    let pair = at.element + at.offset + f.offset;
    let layout = match at.layout.field_at(at.offset + f.offset).map(|f| &f.kind) {
        Some(tags::registry::Kind::Block(l)) => l.clone(),
        _ => return Err(format!("{path}: there is no list here")),
    };
    let have: &[Record] = if own_room(doc, tag, pair, child.size, path)? {
        &[]
    } else {
        have
    };
    let fail = |e: String| format!("{path}: {e}");

    let kept = matches(child, have, want);
    for i in (0..have.len()).rev() {
        if !kept.contains(&Some(i)) {
            doc.block_op(tag, pair, &layout, &BlockOp::Remove(i as u32))
                .map_err(fail)?;
        }
    }
    // The entries as they stand: those kept, in the order they had, then
    // the new ones.
    let mut stay: Vec<usize> = kept.iter().copied().flatten().collect();
    stay.sort_unstable();
    let mut next = stay.len() as u32;
    let mut order = Vec::with_capacity(want.len());
    for k in &kept {
        order.push(match k {
            Some(i) => stay.binary_search(i).map_or(0, |p| p as u32),
            None => {
                doc.block_op(tag, pair, &layout, &BlockOp::Add)
                    .map_err(fail)?;
                next += 1;
                next - 1
            }
        });
    }
    if order.iter().enumerate().any(|(j, p)| j as u32 != *p) {
        doc.reorder(tag, pair, &layout, &order, path)
            .map_err(fail)?;
    }

    let blank = Block::new(layout.blank());
    for (j, (new, k)) in want.iter().zip(&kept).enumerate() {
        let here = format!("{path}[{j}]");
        let made;
        let old = match k {
            Some(i) => &have[*i],
            None => {
                let mut r = defs::from_built_array(child, &blank, 1).map_err(|e| e.to_string())?;
                fill(doc, tag, State::Now, child, &mut r[0], &here)?;
                made = r;
                &made[0]
            }
        };
        let (_, first) = doc.pair(tag, pair).ok_or("the list is gone")?;
        let inner = Place {
            layout: &layout,
            element: first + j as u32 * child.size,
            offset: 0,
        };
        element(doc, tag, child, inner, old, new, &here)?;
    }
    Ok(())
}

/// Which entry of `have` each entry of `want` is written over: an equal
/// one where there is one, and otherwise one that nothing else wants.
fn matches(def: &StructDef, have: &[Record], want: &[Record]) -> Vec<Option<usize>> {
    let equal = |a: &Record, b: &Record| defs::diff(def, a, b).is_empty();
    let mut free = vec![true; have.len()];
    let mut out = vec![None; want.len()];
    for (j, w) in want.iter().enumerate() {
        if have.get(j).is_some_and(|h| equal(h, w)) {
            out[j] = Some(j);
            free[j] = false;
        }
    }
    for (j, w) in want.iter().enumerate() {
        if out[j].is_none()
            && let Some(i) = (0..have.len()).find(|i| free[*i] && equal(&have[*i], w))
        {
            out[j] = Some(i);
            free[i] = false;
        }
    }
    for (j, slot) in out.iter_mut().enumerate() {
        if slot.is_none() {
            // The same place first, for an entry that was only changed.
            let same = free.get(j).copied().unwrap_or(false).then_some(j);
            *slot = same.or_else(|| free.iter().position(|f| *f));
            if let Some(i) = *slot {
                free[i] = false;
            }
        }
    }
    out
}

/// A drag: edits that are one undo step, each made from the tag as it was
/// when the drag began.
#[derive(Clone, Debug)]
pub(crate) struct Run {
    id: u64,
    tag: TagId,
    base: LooseTag,
    /// The newest undo step after its last edit. Another ends the drag.
    step: Option<u64>,
    /// Whether the drag has a step: an edit that changed nothing makes none.
    made: bool,
}

/// One edit's words, or how many there are.
pub(super) fn batch_label(labels: &[String], many: &str) -> Result<String, String> {
    match labels {
        [] => Err("no edit was given".into()),
        [one] => Ok(one.clone()),
        many_of => Ok(format!("{} {many}", many_of.len())),
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// `tag` of the shown map with its unsaved edits, whole.
    pub(crate) fn loose_tag(&self, tag: TagId) -> Result<LooseTag, String> {
        loose(self.shown_tags(), tag)
    }

    /// The drag `id` of `tag`, if it is still the last thing done.
    fn going(&self, tag: TagId, id: u64) -> Option<&Run> {
        let run = self.tag_run.as_ref()?;
        (run.id == id && run.tag == tag && run.step == self.shown_tags().newest_step())
            .then_some(run)
    }

    /// Edits `tag` as one undo step named `label`: `change` takes the whole
    /// tag and gives it back changed, with an answer. Edits with the same
    /// `run` in a row are one step, and each starts from the tag as it was
    /// before the first.
    pub(crate) fn edit_loose<T>(
        &mut self,
        tag: TagId,
        label: String,
        run: Option<u64>,
        change: impl FnOnce(LooseTag) -> Result<(LooseTag, T), String>,
    ) -> Result<T, String> {
        let going = run.and_then(|id| self.going(tag, id)).cloned();
        let base = match &going {
            Some(run) => run.base.clone(),
            None => self.loose_tag(tag)?,
        };
        let (want, answer) = change(base.clone())?;
        let mark = self.shown_tags().undo_len();
        self.tag_step(label.clone(), |app| write(app.shown_tags_mut(), tag, &want))?;
        let made = self.shown_tags().undo_len() > mark;
        let before = going.is_some_and(|r| r.made);
        if made {
            // One step with the edit's name, and with the drag's before it.
            self.shown_tags_mut()
                .squash(mark - usize::from(before), label);
        }
        self.tag_run = run.map(|id| Run {
            id,
            tag,
            base,
            step: self.shown_tags().newest_step(),
            made: before || made,
        });
        Ok(answer)
    }
}

#[cfg(test)]
#[path = "tag_record_tests.rs"]
mod tests;
