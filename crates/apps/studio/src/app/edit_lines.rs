//! The draft's changes as edit lines (docs/apps/studio/editor-tags.md, "The
//! document"; the format is docs/tools/workspace/tag-workspace.md, "Edits
//! are data"). The tag editor holds the bytes; this is the same change
//! said by field path, as `tag.set` takes it. The window's field rows and
//! `tag.set` both write bytes through `TagDoc`, so the lines come from the
//! document's state, not from which of them wrote: the same field set
//! either way is the same line.
//!
//! The lines say the draft against Saved (the disc and the enabled
//! packages, `TagDoc::fold_base`): only what Save has yet to write. A
//! list's elements are matched to Saved's by their origins
//! (`TagDoc::origins_at`): what was removed, added and moved is the tag's
//! `block` lines, in that order, then each field that differs is a `set`
//! line by its address (`crates/tools/tag-document/src/field_addr.rs`): a named field by its value,
//! a field with no name as `+0x<offset>` hex bytes, a data reference's
//! payload as `#data` hex. A line's `from` is the disc's value, given only
//! where the path reaches the same element on the disc.
//!
//! A change no line can say is named in [`Lines::skipped`], never dropped
//! quietly: a raw pointer, a word or a BSP descriptor, and a changed byte
//! of the tag no line says.
use std::collections::BTreeSet;

use ::workspace::{BlockLine, Op, SetLine, TagEdit, hex_text};
use map::TagId;
use serde_json::{Value, json};
use tags::registry::{Kind, Layout};

use super::field_addr::{FieldAddr, FieldPath};
use super::tag_api;
use super::tag_doc::{Access, TagDoc};

/// The lines of the changed tags, and what they leave out.
#[derive(Debug, Default)]
pub struct Lines {
    /// One entry per changed tag that has at least one line, by tag.
    pub edits: Vec<TagEdit>,
    /// Every tag with an unsaved change, whether or not it has a line.
    pub changed: BTreeSet<String>,
    /// What a line cannot say, with the tag and the field.
    pub skipped: Vec<String>,
    /// Each change with its address and three values, in walk order: what
    /// the Changes account (`app/tag_changes.rs`) and Save's receipt read.
    pub items: Vec<Item>,
}

/// What kind of line says an [`Item`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    /// A `set` line (field, `+0x` bytes or `#data` payload).
    Set,
    /// One of the tag's `block` lines.
    Block,
    /// No line: [`Item::needs_export`] says why.
    None,
}

/// One change of the draft against Saved.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// `<group>:<path>`.
    pub tag_ref: String,
    pub addr: FieldAddr,
    pub kind: LineKind,
    /// The line's path: the `set` line's, or the list's for a block line.
    pub line: String,
    pub disc: Value,
    pub saved: Value,
    pub draft: Value,
    /// The draft is the disc's value again: Save takes the field out of the
    /// package where it can.
    pub reset: bool,
    pub needs_export: Option<String>,
}

/// `<group>:<path>`, the form an edit line names a tag by; none for a tag
/// the map has no path for.
pub fn tag_ref(doc: &TagDoc, id: TagId) -> Option<String> {
    let t = doc.tag(id)?;
    (!t.name.starts_with('#')).then(|| format!("{}:{}", tags::defs::fourcc_text(t.group), t.name))
}

/// The edit lines of every tag of `doc` with an unsaved change.
pub fn of_doc(doc: &TagDoc) -> Lines {
    let mut out = Lines::default();
    for t in doc.tags() {
        if !doc.is_changed(t.id) {
            continue;
        }
        collect_tag(doc, t.id, &mut out);
    }
    out
}

/// The edit lines of one tag's unsaved changes, with what they leave out.
pub fn of_one(doc: &TagDoc, id: TagId) -> Lines {
    let mut out = Lines::default();
    if doc.is_changed(id) {
        collect_tag(doc, id, &mut out);
    }
    out
}

/// The named field edits that can be packaged from one tag document.
pub fn of_tag(doc: &TagDoc, id: TagId) -> Option<TagEdit> {
    of_one(doc, id).edits.pop()
}

/// The lines that make the whole of tag `id` out of an empty one of its
/// group, with what no line says: a copy of a tag, for a build that has
/// only this document's word for it (`App::brought_into`).
pub fn whole(doc: &TagDoc, id: TagId) -> Option<(TagEdit, Vec<String>)> {
    let name = tag_ref(doc, id)?;
    let (at, layout) = (doc.tag(id)?.address, doc.layout(id)?);
    let mut walk = Walk::new(doc, id, &name)?;
    walk.element(at, None, layout, &FieldPath::root(), false);
    let (block, set, skipped) = (walk.blocks, walk.sets, walk.skipped);
    Some((TagEdit { tag: name, was: None, block, set }, skipped))
}

fn collect_tag(doc: &TagDoc, id: TagId, out: &mut Lines) {
    let Some(name) = tag_ref(doc, id) else {
        out.skipped
            .push(format!("tag {:#010x}: the map gives it no path", id.0));
        return;
    };
    out.changed.insert(name.clone());
    let Some(tag) = doc.tag(id) else { return };
    if !matches!(tag.access, Access::Edit) {
        return;
    }
    let Some(layout) = doc.layout(id) else { return };
    let Some(mut walk) = Walk::new(doc, id, &name) else { return };
    walk.element(tag.address, Some(tag.address), layout, &FieldPath::root(), true);
    if walk.skipped.is_empty() {
        // Every changed byte of the tag's own payload is a line's: one no
        // line says (padding, bytes no walk reaches) is not in the package.
        let left: Vec<u32> = doc
            .changed_addresses(id)
            .into_iter()
            .filter(|&a| !walk.covered.iter().any(|&(at, len)| a >= at && a - at < len))
            .collect();
        if let Some(&first) = left.first() {
            let n = left.len();
            let why = format!(
                "{n} changed byte{} from +{:#x} that no field line says",
                if n == 1 { "" } else { "s" },
                first - tag.address
            );
            walk.skipped.push(format!("{name}: {why}"));
            walk.items.push(Item {
                tag_ref: name.clone(),
                addr: FieldAddr {
                    tag: id,
                    path: FieldPath::new(format!("+{:#x}", first - tag.address)),
                    region: walk.region,
                    at: first,
                    len: 1,
                },
                kind: LineKind::None,
                line: String::new(),
                disc: Value::Null,
                saved: Value::Null,
                draft: Value::Null,
                reset: false,
                needs_export: Some(why),
            });
        }
    }
    out.skipped.extend(walk.skipped);
    out.items.extend(walk.items);
    if !walk.sets.is_empty() || !walk.blocks.is_empty() {
        out.edits.push(TagEdit {
            tag: name.clone(),
            was: None,
            block: walk.blocks,
            set: walk.sets,
        });
    }
}

struct Walk<'a> {
    doc: &'a TagDoc,
    tag: TagId,
    name: &'a str,
    region: super::field_addr::Region,
    sets: Vec<SetLine>,
    blocks: Vec<BlockLine>,
    skipped: Vec<String>,
    /// The `(address, length)` of every byte a line says.
    covered: Vec<(u32, u32)>,
    items: Vec<Item>,
}

/// An element of a list matched across Saved and the draft: Saved's by
/// its address there, one the draft made by its draft index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    Saved(u32),
    New(usize),
}

fn u32_at(b: &[u8]) -> u32 {
    u32::from_le_bytes(b[..4].try_into().unwrap())
}

/// Whether `b` is what a blank element has for `f` (`Layout::blank`).
fn is_blank(f: &tags::registry::Field, b: &[u8]) -> bool {
    let none = matches!(f.kind, Kind::TagRef { .. } | Kind::Datum { .. });
    b.iter().all(|&x| x == if none { 0xff } else { 0 })
}

impl<'a> Walk<'a> {
    fn new(doc: &'a TagDoc, tag: TagId, name: &'a str) -> Option<Self> {
        Some(Self {
            doc,
            tag,
            name,
            region: doc.region_of(tag)?,
            sets: Vec::new(),
            blocks: Vec::new(),
            skipped: Vec::new(),
            covered: Vec::new(),
            items: Vec::new(),
        })
    }

    fn addr(&self, path: FieldPath, at: u32, len: u32) -> FieldAddr {
        FieldAddr { tag: self.tag, path, region: self.region, at, len }
    }

    fn skip(&mut self, path: &FieldPath, at: u32, len: u32, why: &str) {
        self.skipped.push(format!("{}: {path}: {why}", self.name));
        let addr = self.addr(path.clone(), at, len);
        self.items.push(Item {
            tag_ref: self.name.to_owned(),
            addr,
            kind: LineKind::None,
            line: String::new(),
            disc: Value::Null,
            saved: Value::Null,
            draft: Value::Null,
            reset: false,
            needs_export: Some(why.to_owned()),
        });
    }

    /// A list's element that a `block` line adds, removes or moves.
    fn block_item(&mut self, path: FieldPath, at: u32, len: u32, saved: Value, draft: Value) {
        let line = path.as_str().rsplit_once('[').map_or(path.as_str(), |(l, _)| l).to_owned();
        let addr = self.addr(path, at, len);
        self.items.push(Item {
            tag_ref: self.name.to_owned(),
            addr,
            kind: LineKind::Block,
            line,
            disc: Value::Null,
            saved,
            draft,
            reset: false,
            needs_export: None,
        });
    }

    /// A `(count, address)` pair as Saved holds it at `twin`.
    fn saved_pair(&self, twin: Option<u32>) -> (u32, u32) {
        twin.and_then(|t| self.doc.read_source(self.tag, t, 8))
            .map_or((0, 0), |b| (u32_at(b), u32_at(&b[4..])))
    }

    /// The element at `at` (laid out as `layout`, path `prefix`) against
    /// Saved's at `twin` (`None`: the draft made it). `guarded`: the path
    /// reaches the same element on the disc, so a line may name the disc's
    /// value as its `from`.
    fn element(&mut self, at: u32, twin: Option<u32>, layout: &Layout, prefix: &FieldPath, guarded: bool) {
        let fresh = twin.is_none();
        for f in &layout.fields {
            let a = at + f.offset;
            let w = f.kind.width();
            let tw = twin.map(|t| t + f.offset);
            let path = match f.kind {
                // Bytes nothing describes are said by their offset, hex.
                Kind::Unknown { .. } => prefix.child(&format!("+{:#x}", f.offset)),
                _ => prefix.of_field(layout, f),
            };
            match &f.kind {
                Kind::Pad { .. } => {}
                Kind::Block(child) => {
                    let Some(draft) = self.doc.block(self.tag, a, child) else {
                        continue;
                    };
                    let saved = self.saved_pair(tw);
                    self.list(&path, a, child, draft, saved, twin.is_some(), guarded);
                }
                Kind::Data => self.data(&path, a, tw, guarded, fresh),
                Kind::Int { .. }
                | Kind::Text { .. }
                | Kind::Float { .. }
                | Kind::Enum { .. }
                | Kind::Flags { .. }
                | Kind::StringId
                | Kind::TagRef { .. }
                | Kind::Datum { .. }
                | Kind::Unknown { .. } => self.field(&path, at, f, tw, guarded),
                _ => {
                    let now = self.doc.read(self.tag, a, w);
                    let then = tw.and_then(|t| self.doc.read_source(self.tag, t, w).map(<[u8]>::to_vec));
                    if fresh || now != then {
                        if fresh && now.as_deref().is_some_and(|b| b.iter().all(|&x| x == 0)) {
                            continue;
                        }
                        self.skip(&path, a, w, "the field's kind is not an edit line yet");
                    }
                }
            }
        }
    }

    /// A plain field: a `set` line when the draft differs from Saved (every
    /// field of a new element that a line can say).
    fn field(&mut self, path: &FieldPath, at: u32, f: &tags::registry::Field, tw: Option<u32>, guarded: bool) {
        let a = at + f.offset;
        let w = f.kind.width();
        let Some(now) = self.doc.read(self.tag, a, w) else {
            return;
        };
        let then = tw.and_then(|t| self.doc.read_source(self.tag, t, w).map(<[u8]>::to_vec));
        // A field the definition does not name, or whose bytes nothing
        // describes, is its bytes at its offset (`+0x<offset>`, hex).
        let raw = path.last().starts_with("+0x");
        match &then {
            Some(t) if *t == now => return,
            // A new element: its zero bytes are the defaults.
            None if raw && now.iter().all(|&b| b == 0) => return,
            _ => {}
        }
        // Cache storage nobody may write is blank in a blank element: a line
        // for it would be refused when the package is read back.
        if then.is_none() && f.reserved && is_blank(f, &now) {
            return;
        }
        // A bare datum of zero names no tag (`defs::ZERO_DATUM`): no line can.
        if then.is_none() && matches!(f.kind, Kind::Datum { .. }) && now.iter().all(|&b| b == 0) {
            return;
        }
        let disc = if guarded && tw == Some(a) { self.doc.read_disc(self.tag, a, w) } else { None };
        let (doc, tag) = (self.doc, self.tag);
        let shown = |b: &[u8]| -> Value {
            if raw { json!(hex_text(b)) } else { tag_api::value_of(doc, tag, at, f, b) }
        };
        let value = shown(&now);
        let line = SetLine::from_json(path.as_str(), &value).map(|mut line| {
            line.from = disc
                .as_deref()
                .and_then(|d| SetLine::from_json(path.as_str(), &shown(d)).ok())
                .map(|l| l.value);
            line
        });
        match line {
            Ok(line) => {
                self.sets.push(line);
                self.covered.push((a, w));
                let addr = self.addr(path.clone(), a, w);
                self.items.push(Item {
                    tag_ref: self.name.to_owned(),
                    addr,
                    kind: LineKind::Set,
                    line: path.as_str().to_owned(),
                    disc: disc.as_deref().map_or(Value::Null, &shown),
                    saved: then.as_deref().map_or(Value::Null, &shown),
                    draft: value,
                    reset: disc.as_deref() == Some(now.as_slice()),
                    needs_export: None,
                });
            }
            Err(why) => self.skip(path, a, w, &why),
        }
    }

    /// A data reference's payload: a `#data` line when its bytes or length
    /// differ from Saved's.
    fn data(&mut self, path: &FieldPath, a: u32, tw: Option<u32>, guarded: bool, fresh: bool) {
        let Some((n, start)) = self.doc.pair(self.tag, a) else {
            return;
        };
        let now = if n == 0 { Some(Vec::new()) } else { self.doc.read(self.tag, start, n) };
        let Some(now) = now else {
            return;
        };
        let (sn, sstart) = self.saved_pair(tw);
        let then = match tw {
            Some(_) if sn == 0 => Some(Vec::new()),
            Some(_) => self.doc.read_source(self.tag, sstart, sn).map(<[u8]>::to_vec),
            None => None,
        };
        if then.as_deref() == Some(now.as_slice()) || (fresh && now.is_empty()) {
            if then.is_some() && (n, start) != (sn, sstart) {
                // The same bytes somewhere else (a grown copy): no line.
                self.covered.push((a, 8));
            }
            return;
        }
        let disc = (guarded && tw == Some(a))
            .then(|| self.doc.read_disc(self.tag, a, 8))
            .flatten()
            .and_then(|p| {
                let (dn, ds) = (u32_at(&p), u32_at(&p[4..]));
                if dn == 0 { Some(Vec::new()) } else { self.doc.read_disc(self.tag, ds, dn) }
            });
        let payload = path.data();
        let mut line = match SetLine::from_json(payload.as_str(), &json!(hex_text(&now))) {
            Ok(line) => line,
            Err(why) => return self.skip(path, a, 8, &why),
        };
        // The guard: the disc payload's SHA-256 (`workspace` edit.rs,
        // `Special::Data`).
        line.from = disc
            .as_deref()
            .and_then(|d| SetLine::from_json(payload.as_str(), &json!(content_hash::Sha256::of(d).to_string())).ok())
            .map(|l| l.value);
        self.sets.push(line);
        self.covered.push((a, 8));
        self.covered.push((start, n));
        // A payload's value in the account: its length and hash.
        let shown = |b: &[u8]| -> Value {
            json!({ "length": b.len(), "sha256": content_hash::Sha256::of(b).to_string() })
        };
        let addr = self.addr(payload.clone(), start, n);
        self.items.push(Item {
            tag_ref: self.name.to_owned(),
            addr,
            kind: LineKind::Set,
            line: payload.as_str().to_owned(),
            disc: disc.as_deref().map_or(Value::Null, shown),
            saved: then.as_deref().map_or(Value::Null, shown),
            draft: shown(&now),
            reset: disc.as_deref() == Some(now.as_slice()),
            needs_export: None,
        });
    }

    /// A list: its elements matched to Saved's, the `block` lines that make
    /// Saved's into the draft's (removes, then adds, then moves), then each
    /// element against its match.
    #[allow(clippy::too_many_arguments)]
    fn list(
        &mut self,
        path: &FieldPath,
        pair: u32,
        child: &std::sync::Arc<Layout>,
        (n, first): (u32, u32),
        (sn, sfirst): (u32, u32),
        has_twin: bool,
        guarded: bool,
    ) {
        let size = child.size;
        let saved: Vec<Key> = (0..sn).map(|j| Key::Saved(sfirst + j * size)).collect();
        let origins: Vec<Option<u32>> = match self.doc.origins_at(self.tag, first) {
            Some(o) => {
                let mut o = o.to_vec();
                o.resize(n as usize, None);
                o
            }
            // No block operation recorded where its elements came from: each
            // is the Saved element at its address, or new. A list a Save grew
            // is Saved's where it lies now, though the disc has no such
            // elements (`TagDoc::element_origin`).
            None => (0..n)
                .map(|i| {
                    let at = first + i * size;
                    if !has_twin {
                        return None;
                    }
                    if saved.contains(&Key::Saved(at)) {
                        return Some(at);
                    }
                    self.doc.element_origin(self.tag, at).ok()
                })
                .collect(),
        };
        let draft: Vec<Key> = origins
            .iter()
            .enumerate()
            .map(|(i, o)| match o {
                Some(a) if saved.contains(&Key::Saved(*a)) => Key::Saved(*a),
                _ => Key::New(i),
            })
            .collect();
        let list = path.as_str().to_owned();
        let mut now = saved.clone();
        let mut lines: Vec<BlockLine> = Vec::new();
        let line = |op: Op, index: Option<usize>, to: Option<usize>| BlockLine {
            path: list.clone(),
            op,
            like: None,
            index,
            to,
        };
        for j in (0..saved.len()).rev() {
            if !draft.contains(&saved[j]) {
                lines.push(line(Op::Remove, Some(j), None));
                now.remove(j);
                self.block_item(path.element(j as u32), sfirst + j as u32 * size, size, json!({ "element": j }), json!({ "element": "removed" }));
            }
        }
        for (i, k) in draft.iter().enumerate() {
            if let Key::New(_) = k {
                lines.push(line(Op::Add, None, None));
                now.push(*k);
                self.block_item(path.element(i as u32), first + i as u32 * size, size, Value::Null, json!({ "element": "added" }));
            }
        }
        for (p, k) in draft.iter().enumerate() {
            let Some(c) = now.iter().position(|x| x == k) else { continue };
            if c != p {
                lines.push(line(Op::Move, Some(c), Some(p)));
                let e = now.remove(c);
                now.insert(p, e);
                if let Key::Saved(_) = k {
                    self.block_item(path.element(p as u32), first + p as u32 * size, size, json!({ "index": c }), json!({ "index": p }));
                }
            }
        }
        let changed = !lines.is_empty();
        if changed || (n, first) != (sn, sfirst) {
            self.covered.push((pair, 8));
        }
        // Saved's slots that hold no element of the draft (the list grew
        // somewhere else, or shrank) are dead: what an operation left in
        // them before the list moved is the block lines', not a field's.
        let readable = sn.checked_mul(size).is_some_and(|len| self.doc.read_source(self.tag, sfirst, len).is_some());
        if readable {
            for j in 0..sn {
                let a = sfirst + j * size;
                let held = a >= first && a - first < n * size;
                if !held {
                    self.covered.push((a, size));
                }
            }
        }
        self.blocks.extend(lines);
        // A `from` names the disc's element only while the list is where
        // the disc has it, as the disc has it.
        let same_on_disc = self
            .doc
            .read_disc(self.tag, pair, 8)
            .is_some_and(|d| (u32_at(&d), u32_at(&d[4..])) == (sn, sfirst));
        let guarded = guarded && !changed && first == sfirst && same_on_disc;
        for (i, k) in draft.iter().enumerate() {
            let at = first + i as u32 * size;
            let twin = match k {
                Key::Saved(a) => Some(*a),
                Key::New(_) => None,
            };
            // A new element's bytes are its lines'; a Saved one somewhere
            // else is the block lines', its fields compared with its twin.
            if twin != Some(at) {
                self.covered.push((at, size));
            }
            self.element(at, twin, child, &path.element(i as u32), guarded && twin == Some(at));
        }
    }
}
