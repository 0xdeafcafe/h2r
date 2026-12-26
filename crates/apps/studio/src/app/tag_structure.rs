//! Structural edits of a tag's lists (docs/apps/studio/tag-editing.md,
//! "Lists (blocks)"): Add, Insert, Duplicate, Paste, Delete, Delete all and
//! Move, of one element or of many, each one undo step with what has to
//! change with it.
//!
//! - **Duplicate** copies deep: the copy's nested lists and data are new
//!   room with the original's bytes, never shared with it ([`copy_plan`]).
//! - **Index fields** that point into the list (a definition note saying
//!   `index into <list>`, [`indexes`], or a row of
//!   [`index_links::LINKS`]) are renumbered in the same step
//!   ([`index_refs`], [`remapped`]).
//! - **Preflight** ([`refusal`]) says why a command is off before it runs;
//!   a refused command changes nothing.
//! - The bar's head line states the count, the range and the room
//!   ([`count_words`]) and where the change is kept ([`destination`]).
//!
//! The form's bar, the element table, the clipboard and `tag.block.*` all
//! run a [`Command`] through [`App::structure`] (the window:
//! `Action::Structure`).
use std::ops::Range;
use std::sync::Arc;

use map::{FourCC, TagId};
use tags::registry::{Field, Kind, Layout};

use super::index_links::{self, Link};
use super::tag_api;
use crate::App;
use crate::app::{BlockOp, TagDoc, TagWrite};

/// A list command: the list's `tag.set` path from the tag's root and what
/// to do to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    pub tag: TagId,
    pub path: String,
    pub op: Op,
}

/// What a [`Command`] does.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// Add, Insert, Duplicate (deep), Delete or Delete all.
    Block(BlockOp),
    /// Put the elements in a new order: the old indices, in it
    /// (`fields::form::moved_order`).
    Move(Vec<u32>),
    /// Insert `count` blank elements, the first at `at`.
    Insert { at: u32, count: u32 },
    /// Delete these elements, in any order.
    Remove(Vec<u32>),
    /// Copy these elements (deep), the copies together after the last of
    /// them, in the list's order.
    Duplicate(Vec<u32>),
    /// Insert copied elements, the first at `at`: each its bytes, laid out
    /// as the list's. Their nested lists and data are left empty.
    Paste { at: u32, elements: Vec<Vec<u8>>, from: PasteFrom },
}

/// Where pasted elements were copied from: whether the entry numbers in
/// them name entries of the tag they go into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasteFrom {
    /// The list they go into: a number into it follows, as a copy's does.
    ThisList,
    /// Another list of the tag: only a number into a list of its own name
    /// can mean another entry here.
    ThisTag,
    /// Another tag, or it is not known: every number is as it was there.
    Elsewhere,
}

/// What a command did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// The list's elements after it.
    pub count: u32,
    /// The first element it made (an add, insert, copy or paste), with its
    /// real index.
    pub index: Option<u32>,
    /// The game searches this list by name: what it made went where its
    /// name does, not where it was asked for.
    pub sorted: bool,
    /// Index fields it renumbered.
    pub renumbered: usize,
    /// What a copy copied besides the element.
    pub copied: Copied,
    /// Entry numbers in pasted elements left as they were copied: they
    /// counted another list's entries.
    pub unchecked: usize,
}

impl Outcome {
    /// What it did besides, for the status line: `; 2 index fields
    /// renumbered`. Empty when it did nothing besides.
    pub fn words(&self) -> String {
        let mut out = String::new();
        let s = |n: usize| if n == 1 { "" } else { "s" };
        if self.renumbered > 0 {
            out.push_str(&format!("; {} index field{} renumbered", self.renumbered, s(self.renumbered)));
        }
        if self.unchecked > 0 {
            out.push_str(&format!(
                "; {} index number{} in them left as copied, check {}",
                self.unchecked,
                s(self.unchecked),
                if self.unchecked == 1 { "it" } else { "them" }
            ));
        }
        out
    }
}

/// The nested lists, their elements and the data a deep copy copies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Copied {
    pub lists: u32,
    pub elements: u32,
    pub data: u32,
}

impl Copied {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The tooltip's count: `copies 3 lists, 41 elements, 1 data`.
    pub fn words(&self) -> Option<String> {
        if self.is_empty() {
            return None;
        }
        let mut parts = Vec::new();
        let plural = |n: u32, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        if self.lists > 0 {
            parts.push(plural(self.lists, "list", "lists"));
            parts.push(plural(self.elements, "element", "elements"));
        }
        if self.data > 0 {
            parts.push(plural(self.data, "data", "data"));
        }
        Some(format!("copies {}", parts.join(", ")))
    }
}

/// A list as a command finds it.
#[derive(Clone, Debug)]
pub struct List {
    /// The address of its `(count, address)` pair.
    pub pair: u32,
    pub child: Arc<Layout>,
    pub count: u32,
    /// The first element's address.
    pub address: u32,
    /// Elements it holds without growing (`TagDoc::capacity`).
    pub capacity: u32,
    /// Its field's name in the definitions: what an index note names.
    pub field: String,
    /// The name in words.
    pub label: String,
    /// The `tag.set` path of the element that holds it, with its trailing
    /// dot (`parts[1].`); empty for the tag's root.
    pub owner: String,
}

/// The list at `path`.
pub fn list(doc: &TagDoc, tag: TagId, path: &str) -> Result<List, String> {
    let (at, layout, f) = tag_api::resolve(doc, tag, path)?;
    let Kind::Block(child) = &f.kind else {
        return Err(format!("{path} is not a list"));
    };
    let pair = at + f.offset;
    let (count, address) = doc
        .block(tag, pair, child)
        .ok_or("the list's elements are outside the tag's address space")?;
    let step = tag_api::step_name(&layout, &f);
    let owner = path.strip_suffix(step.as_str()).unwrap_or("").to_owned();
    Ok(List {
        pair,
        child: child.clone(),
        count,
        address,
        capacity: doc.capacity(tag, pair),
        field: f.name.clone(),
        label: crate::fields::row::label(&f),
        owner,
    })
}

// --- The head line ---

/// Where a list command's change is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination {
    /// A package line says it.
    Package,
    /// Only a saved or exported map holds it.
    ExportMap,
}

impl Destination {
    pub fn words(self) -> &'static str {
        match self {
            Self::Package => "edits save to the package",
            Self::ExportMap => "edits need Export map",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Package => "package",
            Self::ExportMap => "export_map",
        }
    }
}

/// Where a command on the list at `path` is kept. A package says field
/// values by `set` line (`app::edit_lines`); a list that grew, shrank or
/// moved is named in its `skipped` and only a saved or exported map holds
/// it. The `block` and `data` patch ops of the package format say them;
/// when the edit lines write those, this answers [`Destination::Package`]
/// for the commands they say. This is the one place the bar, the table
/// and `tag.table` ask.
pub fn destination(_doc: &TagDoc, _tag: TagId, _list: &List, _op: &Op) -> Destination {
    Destination::ExportMap
}

/// Groups a count by thousands: `2,048`.
pub fn thousands(n: u32) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (k, c) in digits.chars().enumerate() {
        if k > 0 && (digits.len() - k) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Occupied slots and room in the source. Once a list has grown past
/// its allocation, the source size is no longer a useful denominator.
pub fn count_words(count: u32, capacity: u32) -> String {
    if count <= capacity {
        format!("{} of {}", thousands(count), thousands(capacity))
    } else {
        let noun = if count == 1 { "element" } else { "elements" };
        format!("{} {noun}", thousands(count))
    }
}

/// Whether the list may grow past its room: growing is on, and the list
/// is not a structure BSP's or in room that grew and is not yet saved.
pub fn can_grow(doc: &TagDoc, tag: TagId, list: &List) -> bool {
    doc.allow_growth
        && doc.tag(tag).is_some_and(|t| t.bsp.is_none())
        && !doc.is_grown_room(list.pair)
}

// --- Preflight ---

/// Why the entries of a list the game searches by name do not move.
const BY_NAME: &str = "the game finds these by their names, so they stay in the order it searches them in";

/// Why `op` may not run on `list`, if it may not. Checked before the
/// command, so a refused command changes nothing.
pub fn refusal(doc: &TagDoc, tag: TagId, list: &List, op: &Op) -> Option<String> {
    if let Some(why) = doc.refusal(tag) {
        return Some(why.to_owned());
    }
    match op {
        Op::Block(BlockOp::Duplicate(i)) if *i >= list.count => Some("no such element".into()),
        Op::Block(BlockOp::Duplicate(i)) => match copy_plan(doc, tag, list, *i) {
            Ok(plan) if plan.is_empty() => doc
                .block_refusal(tag, list.pair, &list.child, &BlockOp::Duplicate(*i))
                .map(str::to_owned),
            Ok(_) => None,
            Err(why) => Some(why),
        },
        Op::Block(op) => doc.block_refusal(tag, list.pair, &list.child, op).map(str::to_owned),
        Op::Insert { at, count } => room_refusal(doc, tag, list, *at, *count as usize),
        Op::Paste { at, elements, .. } => {
            let size = list.child.size as usize;
            if elements.iter().any(|e| e.len() != size) {
                return Some(format!("a copied element is not laid out as {}'s are", list.label));
            }
            room_refusal(doc, tag, list, *at, elements.len())
        }
        Op::Remove(indices) | Op::Duplicate(indices) => {
            let named = picked(indices);
            let Some(&last) = named.last() else {
                return Some("no element was named".into());
            };
            if last >= list.count {
                return Some(format!("{} has {} elements: none is at {last}", list.label, list.count));
            }
            if matches!(op, Op::Remove(_)) {
                return None;
            }
            match copies_plan(doc, tag, list, &named) {
                Ok(plan) if plan.is_empty() => room_refusal(doc, tag, list, last + 1, named.len()),
                Ok(_) => None,
                Err(why) => Some(why),
            }
        }
        Op::Move(order) => {
            let mut sorted = order.clone();
            sorted.sort_unstable();
            if !sorted.iter().copied().eq(0..list.count) {
                Some(format!("a new order names each of the {} elements once", list.count))
            } else if order.iter().copied().eq(0..list.count) {
                Some("Already there".into())
            } else if !super::string_ids::order_is_searchable(doc, tag, list, order) {
                Some(BY_NAME.into())
            } else {
                None
            }
        }
    }
}

/// Why `count` more elements may not go in at `at`, if they may not: room
/// for all of them, in the list as it is or by growing it.
fn room_refusal(doc: &TagDoc, tag: TagId, list: &List, at: u32, count: usize) -> Option<String> {
    if count == 0 {
        return Some("no element was named".into());
    }
    if at > list.count {
        return Some(format!("{} has {} elements: nothing is before {at}", list.label, list.count));
    }
    if (list.count as usize).saturating_add(count) <= list.capacity as usize {
        return None;
    }
    doc.growth_refusal(tag, list.pair, &list.child).map(str::to_owned)
}

/// Whether the list is full: no room left, and growing it refused. A
/// full list's Add, Insert and Duplicate say so in their label.
pub fn is_full(doc: &TagDoc, tag: TagId, list: &List) -> bool {
    list.count >= list.capacity && !can_grow(doc, tag, list)
}

// --- Deep copy ---

/// What a copy of element `i` copies besides its own bytes, or why it
/// cannot be copied. An element with no nested elements or data is copied
/// as it is. One with them needs room for the copy in the list as it is
/// (a copy in grown room could not hold new room of its own until the map
/// is saved), growing on for the nested room, and nested elements with no
/// lists or data of their own: a copy goes one level deep.
pub fn copy_plan(doc: &TagDoc, tag: TagId, list: &List, i: u32) -> Result<Copied, String> {
    if i >= list.count {
        return Err("no such element".into());
    }
    let size = list.child.size;
    let at = list.address + i * size;
    let mut plan = Copied::default();
    for f in &list.child.fields {
        match &f.kind {
            Kind::Block(child) => {
                let (n, a) = doc
                    .block(tag, at + f.offset, child)
                    .ok_or_else(|| format!("{}: its elements are outside the tag's address space", f.name))?;
                if n == 0 {
                    continue;
                }
                if let Some(j) = (0..n).find(|&j| has_children(doc, tag, a + j * child.size, child)) {
                    return Err(format!(
                        "{} {j} has lists or data of its own: a copy goes one level deep",
                        crate::fields::row::label(f)
                    ));
                }
                plan.lists += 1;
                plan.elements += n;
            }
            Kind::Data => {
                let (len, _) = doc.pair(tag, at + f.offset).unwrap_or((0, 0));
                if len > 0 {
                    plan.data += 1;
                }
            }
            _ => {}
        }
    }
    if plan.is_empty() {
        return Ok(plan);
    }
    if doc.is_grown_room(list.address) {
        return Err("the list lies in room that grew and is not saved yet: save, reopen the map, then copy".into());
    }
    if list.count >= list.capacity {
        return Err(format!(
            "{} is full: a copy with nested lists or data needs room in the list as it is",
            list.label
        ));
    }
    if !doc.allow_growth {
        return Err("a copy's nested lists and data need new room: turn on Edit > Allow growing full blocks".into());
    }
    Ok(plan)
}

/// [`copy_plan`] of several elements: what their copies copy between them.
pub fn copies_plan(doc: &TagDoc, tag: TagId, list: &List, indices: &[u32]) -> Result<Copied, String> {
    let mut all = Copied::default();
    for &i in indices {
        let one = copy_plan(doc, tag, list, i)?;
        all.lists += one.lists;
        all.elements += one.elements;
        all.data += one.data;
    }
    if !all.is_empty() && list.count as usize + indices.len() > list.capacity as usize {
        return Err(format!(
            "{} has room for {} more: copies with nested lists or data need room in the list as it is",
            list.label,
            list.capacity - list.count.min(list.capacity)
        ));
    }
    Ok(all)
}

/// Whether the element at `at` has a nested list with elements or data
/// with bytes.
fn has_children(doc: &TagDoc, tag: TagId, at: u32, layout: &Layout) -> bool {
    layout.fields.iter().any(|f| {
        matches!(f.kind, Kind::Block(_) | Kind::Data)
            && doc.pair(tag, at + f.offset).is_none_or(|(n, _)| n != 0)
    })
}

/// Copy element `i` to `i + 1`, its nested lists and data to new room.
fn duplicate(doc: &mut TagDoc, tag: TagId, list: &List, i: u32, plan: Copied) -> Result<(), String> {
    if plan.is_empty() {
        return doc.block_op(tag, list.pair, &list.child, &BlockOp::Duplicate(i));
    }
    doc.block_op(tag, list.pair, &list.child, &BlockOp::Insert(i + 1))?;
    let (_, a) = doc.block(tag, list.pair, &list.child).ok_or("the list moved out of the tag")?;
    let size = list.child.size;
    copy_element(doc, tag, a + i * size, a + (i + 1) * size, &list.child, true)
}

/// Copy the element at `from` over the blank one at `to`: its own bytes
/// (not its `(count, address)` pairs), then, `deep`, each nested list's
/// elements and each data's bytes into new room of the copy's.
fn copy_element(doc: &mut TagDoc, tag: TagId, from: u32, to: u32, layout: &Layout, deep: bool) -> Result<(), String> {
    let src = doc.read(tag, from, layout.size).ok_or("the element is outside the tag")?;
    let pairs: Vec<(u32, u32)> = layout
        .fields
        .iter()
        .filter(|f| matches!(f.kind, Kind::Block(_) | Kind::Data))
        .map(|f| (f.offset, f.offset + 8))
        .collect();
    // The runs between the pairs, each one write.
    let mut start = 0u32;
    let mut runs = Vec::new();
    for &(lo, hi) in &pairs {
        if lo > start {
            runs.push((start, lo));
        }
        start = start.max(hi);
    }
    if start < layout.size {
        runs.push((start, layout.size));
    }
    for (lo, hi) in runs {
        doc.write(TagWrite {
            tag,
            address: to + lo,
            bytes: src[lo as usize..hi as usize].to_vec(),
            label: format!("copy {}", layout.name),
            merge: None,
        })?;
    }
    if !deep {
        return Ok(());
    }
    for f in &layout.fields {
        match &f.kind {
            Kind::Block(child) => {
                let (n, _) = doc.block(tag, from + f.offset, child).unwrap_or((0, 0));
                for _ in 0..n {
                    doc.block_op(tag, to + f.offset, child, &BlockOp::Add)?;
                }
                if n == 0 {
                    continue;
                }
                let (_, sa) = doc.block(tag, from + f.offset, child).ok_or("the nested list moved")?;
                let (_, da) = doc.block(tag, to + f.offset, child).ok_or("the copy's nested list moved")?;
                for j in 0..n {
                    copy_element(doc, tag, sa + j * child.size, da + j * child.size, child, false)?;
                }
            }
            Kind::Data => {
                let (len, a) = doc.pair(tag, from + f.offset).unwrap_or((0, 0));
                if len == 0 {
                    continue;
                }
                let bytes = doc.read(tag, a, len).ok_or("the data is outside the tag")?;
                doc.resize_data(tag, to, layout, f.offset, &bytes, &f.name)?;
            }
            _ => {}
        }
    }
    Ok(())
}

// --- Index fields ---

/// The list a field indexes: an integer whose definition note says
/// `index into <list>`, where `<list>` is the list field's name (the
/// `jmad` definitions' `0x0 i16 sound -- E index into sound_references`).
/// [`index_links::LINKS`] has the ones no note says this way.
pub fn indexes(f: &Field) -> Option<&str> {
    if !matches!(f.kind, Kind::Int { count: 1, .. }) {
        return None;
    }
    const WORDS: &str = "index into ";
    let at = f.meaning.find(WORDS)?;
    let rest = &f.meaning[at + WORDS.len()..];
    let name = rest
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .next()?;
    (!name.is_empty()).then_some(name)
}

/// Whether a field of `layout` or of a list under it indexes lists named
/// `name`: the walk for index fields goes only where one can be.
fn mentions(layout: &Layout, name: &str, depth: u32) -> bool {
    depth < 16
        && layout.fields.iter().any(|f| {
            indexes(f) == Some(name)
                || matches!(&f.kind, Kind::Block(child) if mentions(child, name, depth + 1))
        })
}

/// A field that holds an index into a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexRef {
    /// Its `tag.set` path.
    pub path: String,
    pub address: u32,
    pub bytes: u8,
    pub signed: bool,
    /// The index it holds; `-1` (signed) for none.
    pub value: i64,
}

/// Every field of the tag that holds an index into the list at `path`:
/// an index field whose nearest element with a list of that name (itself,
/// or one it is inside) is the element holding this list, and the ones
/// [`index_links::LINKS`] ties to the list.
pub fn index_refs(doc: &TagDoc, tag: TagId, path: &str) -> Vec<IndexRef> {
    let Ok(list) = list(doc, tag, path) else {
        return Vec::new();
    };
    let (Some(root), Some(t)) = (doc.layout(tag).cloned(), doc.tag(tag)) else {
        return Vec::new();
    };
    let place = format!("{}{}", index_links::place(&list.owner), list.field);
    let links: Links = index_links::into_list(t.group, &place).into_iter().map(|l| (l, l.field)).collect();
    let mut out = Vec::new();
    if !links.is_empty() || mentions(&root, &list.field, 0) {
        let walk = Walk { doc, tag, name: &list.field, owner: &list.owner };
        walk.element(t.address, &root, "", None, &links, &mut out, 0);
    }
    out
}

/// The rows of [`index_links::LINKS`] a walk still follows, each with what
/// is left of its field's place from the element the walk is at.
type Links = Vec<(&'static Link, &'static str)>;

struct Walk<'w> {
    doc: &'w TagDoc,
    tag: TagId,
    name: &'w str,
    owner: &'w str,
}

impl Walk<'_> {
    #[allow(clippy::too_many_arguments)]
    fn element<'p>(
        &self,
        at: u32,
        layout: &Layout,
        prefix: &'p str,
        nearest: Option<&'p str>,
        links: &Links,
        out: &mut Vec<IndexRef>,
        depth: u32,
    ) {
        if depth > 16 {
            return;
        }
        let holds = layout
            .fields
            .iter()
            .any(|f| f.name == self.name && matches!(f.kind, Kind::Block(_)));
        let here = if holds { Some(prefix) } else { nearest };
        for f in &layout.fields {
            if let Kind::Int { bytes, signed, count: 1, .. } = &f.kind
                && self.names_entry(at, layout, prefix, here, links, f)
            {
                let address = at + f.offset;
                if let Some(b) = self.doc.read(self.tag, address, u32::from(*bytes)) {
                    out.push(IndexRef {
                        path: format!("{prefix}{}", tag_api::step_name(layout, f)),
                        address,
                        bytes: *bytes,
                        signed: *signed,
                        value: int_value(&b, *signed),
                    });
                }
            }
            let Kind::Block(child) = &f.kind else { continue };
            let inside: Links = links
                .iter()
                .filter_map(|&(l, rest)| {
                    let (step, rest) = rest.split_once('.')?;
                    (step == f.name).then_some((l, rest))
                })
                .collect();
            if (!inside.is_empty() || mentions(child, self.name, 0))
                && let Some((n, a)) = self.doc.block(self.tag, at + f.offset, child)
            {
                let step = tag_api::step_name(layout, f);
                for i in 0..n {
                    let inner = format!("{prefix}{step}[{i}].");
                    self.element(a + i * child.size, child, &inner, here, &inside, out, depth + 1);
                }
            }
        }
    }

    /// Whether field `f` of the element at `at` names an entry of the list
    /// this walk is for.
    fn names_entry(&self, at: u32, layout: &Layout, prefix: &str, here: Option<&str>, links: &Links, f: &Field) -> bool {
        let Some((link, _)) = links.iter().find(|(_, rest)| *rest == f.name) else {
            return indexes(f) == Some(self.name) && here == Some(self.owner);
        };
        index_links::same_branch(self.owner, prefix)
            && link.other.is_none_or(|beside| {
                layout.fields.iter().find(|o| o.name == beside).is_some_and(|o| {
                    let Kind::Int { bytes, signed, .. } = &o.kind else { return false };
                    self.doc
                        .read(self.tag, at + o.offset, u32::from(*bytes))
                        .is_some_and(|b| int_value(&b, *signed) == -1)
                })
            })
    }
}

/// How many entry numbers the element `bytes` of the list at `place`
/// ([`index_links::place`]) of a `group` tag holds: into the list named
/// `only`, or into any. What a paste from another tag leaves as copied.
fn entry_numbers(group: FourCC, place: &str, layout: &Layout, bytes: &[u8], only: Option<&str>) -> usize {
    layout
        .fields
        .iter()
        .filter(|f| {
            let Kind::Int { bytes: width, signed, count: 1, .. } = &f.kind else { return false };
            let field = format!("{place}.{}", f.name);
            let list = index_links::LINKS
                .iter()
                .find(|l| l.group == group.0 && l.field == field)
                .map(|l| l.list.rsplit('.').next().unwrap_or(l.list))
                .or_else(|| indexes(f));
            let at = f.offset as usize;
            list.is_some_and(|l| only.is_none_or(|o| o == l))
                && bytes
                    .get(at..at + usize::from(*width))
                    // None is -1, or all ones where the field has no sign.
                    .is_some_and(|b| int_value(b, *signed) >= 0 && b.iter().any(|&x| x != 0xff))
        })
        .count()
}

fn int_value(b: &[u8], signed: bool) -> i64 {
    let mut word = [0u8; 8];
    word[..b.len()].copy_from_slice(b);
    let v = u64::from_le_bytes(word);
    let bits = 8 * b.len() as u32;
    if signed && bits < 64 && (v >> (bits - 1)) & 1 == 1 {
        (v | (u64::MAX << bits)) as i64
    } else {
        v as i64
    }
}

fn encode(v: i64, bytes: u8) -> Vec<u8> {
    (v as u64).to_le_bytes()[..usize::from(bytes)].to_vec()
}

/// The elements a command names, in the list's order, once each.
pub fn picked(indices: &[u32]) -> Vec<u32> {
    let mut v = indices.to_vec();
    v.sort_unstable();
    v.dedup();
    v
}

/// The elements `op` makes in a list of `n`: their indices after it.
fn fresh(op: &Op, n: u32) -> Range<u32> {
    let run = |at: u32, count: usize| at..at + count as u32;
    match op {
        Op::Block(BlockOp::Add) => run(n, 1),
        Op::Block(BlockOp::Insert(i)) => run(*i, 1),
        Op::Block(BlockOp::Duplicate(i)) => run(i + 1, 1),
        Op::Insert { at, count } => run(*at, *count as usize),
        Op::Duplicate(v) => {
            let from = picked(v);
            run(from.last().map_or(n, |i| i + 1), from.len())
        }
        Op::Paste { at, elements, .. } => run(*at, elements.len()),
        Op::Block(BlockOp::Remove(_) | BlockOp::Clear) | Op::Remove(_) | Op::Move(_) => 0..0,
    }
}

/// Where an index `v` into a list of `n` elements goes after `op`: none
/// when the element it named is gone. A negative index (none) and one
/// past the list stay as they are.
pub fn remapped(op: &Op, n: u32, v: i64) -> Option<i64> {
    if v < 0 || v >= i64::from(n) {
        return Some(v);
    }
    let k = v as u32;
    match op {
        Op::Block(BlockOp::Remove(i)) if k == *i => None,
        Op::Block(BlockOp::Remove(i)) => Some(if k > *i { v - 1 } else { v }),
        Op::Block(BlockOp::Clear) => None,
        Op::Remove(gone) if gone.contains(&k) => None,
        Op::Remove(gone) => Some(v - picked(gone).iter().filter(|&&i| i < k).count() as i64),
        Op::Move(order) => order.iter().position(|&o| o == k).map(|p| p as i64),
        // The rest make elements: the ones from there on move up.
        _ => {
            let new = fresh(op, n);
            Some(if k >= new.start { v + i64::from(new.end - new.start) } else { v })
        }
    }
}

/// The index fields `op` would change, from the list's `n` elements: what
/// the bar says before the command (`3 index fields renumber: actions[0].animation, …`).
pub fn renumber_preview(refs: &[IndexRef], op: &Op, n: u32) -> Option<String> {
    let moved: Vec<&IndexRef> = refs
        .iter()
        .filter(|r| remapped(op, n, r.value) != Some(r.value))
        .collect();
    let first = moved.first()?;
    let more = if moved.len() > 1 { ", \u{2026}" } else { "" };
    Some(format!(
        "{} index field{} renumber{}: {}{more}",
        moved.len(),
        if moved.len() == 1 { "" } else { "s" },
        if moved.len() == 1 { "s" } else { "" },
        first.path
    ))
}

/// The element a path is in or under, of the list at `list`:
/// `parts[3].value` is in 3 of `parts`.
fn entry_of(path: &str, list: &str) -> Option<u32> {
    path.strip_prefix(list)?.strip_prefix('[')?.split(']').next()?.parse().ok()
}

/// Renumber the index fields into the list at `path` after `op` changed
/// it from `n` elements. A field that named a deleted element is set to
/// none (`-1`) when it is signed. A new blank element's own fields are
/// left at their defaults, and one pasted from elsewhere keeps the numbers
/// it came with ([`Outcome::unchecked`]); a copy of an element of this
/// list follows as the element it copies does.
fn renumber(doc: &mut TagDoc, tag: TagId, path: &str, op: &Op, n: u32) -> Result<usize, String> {
    let own = match op {
        Op::Block(BlockOp::Add | BlockOp::Insert(_)) | Op::Insert { .. } => fresh(op, n),
        Op::Paste { from, .. } if *from != PasteFrom::ThisList => fresh(op, n),
        _ => 0..0,
    };
    let mut done = 0;
    for r in index_refs(doc, tag, path) {
        if !own.is_empty() && entry_of(&r.path, path).is_some_and(|k| own.contains(&k)) {
            continue;
        }
        let to = match remapped(op, n, r.value) {
            Some(v) => v,
            None if r.signed => -1,
            None => continue,
        };
        if to == r.value {
            continue;
        }
        doc.write(TagWrite {
            tag,
            address: r.address,
            bytes: encode(to, r.bytes),
            label: format!("renumber {}", r.path),
            merge: None,
        })?;
        done += 1;
    }
    Ok(done)
}

// --- Running a command ---

/// The undo step's name, as the Changes row reads it:
/// `Sound references: + element 78 (copy of 0)`.
pub fn step_label(list: &List, op: &Op) -> String {
    let name = &list.label;
    let n = list.count;
    let elements = |m: usize| format!("{m} element{}", if m == 1 { "" } else { "s" });
    match op {
        Op::Block(BlockOp::Add) => format!("{name}: + element {n}"),
        Op::Block(BlockOp::Insert(i)) => format!("{name}: + element {i}"),
        Op::Block(BlockOp::Duplicate(i)) => format!("{name}: + element {} (copy of {i})", i + 1),
        Op::Block(BlockOp::Remove(i)) => format!("{name}: \u{2212} element {i}"),
        Op::Block(BlockOp::Clear) => format!("{name}: \u{2212} all {n} elements"),
        Op::Insert { at, count } => format!("{name}: + {} at {at}", elements(*count as usize)),
        Op::Remove(v) => match picked(v)[..] {
            [i] => format!("{name}: \u{2212} element {i}"),
            ref v => format!("{name}: \u{2212} {}", elements(v.len())),
        },
        Op::Duplicate(v) => match picked(v)[..] {
            [i] => format!("{name}: + element {} (copy of {i})", i + 1),
            ref v => format!("{name}: + {} (copies)", elements(v.len())),
        },
        Op::Paste { at, elements: e, .. } => format!("{name}: + {} pasted at {at}", elements(e.len())),
        Op::Move(_) => format!("{name}: elements moved"),
    }
}

/// Run `cmd` on `doc` as one undo step: all of it or, refused, none.
pub fn apply(doc: &mut TagDoc, cmd: &Command) -> Result<Outcome, String> {
    let label = step_label(&list(doc, cmd.tag, &cmd.path)?, &cmd.op);
    let mark = doc.undo_len();
    doc.seal();
    match run(doc, cmd) {
        Ok(outcome) => {
            if doc.undo_len() > mark + 1 {
                doc.squash(mark, label);
            }
            doc.seal();
            Ok(outcome)
        }
        Err(e) => {
            doc.rollback(mark);
            Err(e)
        }
    }
}

pub(crate) fn run(doc: &mut TagDoc, cmd: &Command) -> Result<Outcome, String> {
    let tag = cmd.tag;
    let list = list(doc, tag, &cmd.path)?;
    if let Some(why) = refusal(doc, tag, &list, &cmd.op) {
        return Err(why);
    }
    let n = list.count;
    let size = list.child.size;
    let mut copied = Copied::default();
    let mut unchecked = 0;
    match &cmd.op {
        Op::Block(BlockOp::Duplicate(i)) => {
            copied = copy_plan(doc, tag, &list, *i)?;
            duplicate(doc, tag, &list, *i, copied)?;
        }
        Op::Block(op) => doc.block_op(tag, list.pair, &list.child, op)?,
        Op::Insert { at, count } => {
            append(doc, tag, &list, *count)?;
            settle(doc, tag, &list, *count, *at, &cmd.path)?;
        }
        Op::Remove(indices) => {
            // The ones that go move to the end in one write, then the list
            // is that much shorter: hundreds go without the rest of the
            // list written again for each.
            let gone = picked(indices);
            let kept = (0..n).filter(|i| gone.binary_search(i).is_err());
            let order: Vec<u32> = kept.chain(gone.iter().copied()).collect();
            if !order.iter().copied().eq(0..n) {
                doc.reorder(tag, list.pair, &list.child, &order, &format!("move elements of {}", cmd.path))?;
            }
            for k in 0..gone.len() as u32 {
                doc.block_op(tag, list.pair, &list.child, &BlockOp::Remove(n - 1 - k))?;
            }
        }
        Op::Duplicate(indices) => {
            let from = picked(indices);
            let m = from.len() as u32;
            copied = copies_plan(doc, tag, &list, &from)?;
            append(doc, tag, &list, m)?;
            // The list may have moved to grown room: read where it is.
            let (_, a) = doc.block(tag, list.pair, &list.child).ok_or("the list moved out of the tag")?;
            for (k, i) in from.iter().enumerate() {
                copy_element(doc, tag, a + i * size, a + (n + k as u32) * size, &list.child, !copied.is_empty())?;
            }
            settle(doc, tag, &list, m, fresh(&cmd.op, n).start, &cmd.path)?;
        }
        Op::Paste { at, elements, from } => {
            let m = elements.len() as u32;
            append(doc, tag, &list, m)?;
            let (_, a) = doc.block(tag, list.pair, &list.child).ok_or("the list moved out of the tag")?;
            let group = doc.tag(tag).ok_or("the tag is gone")?.group;
            let place = format!("{}{}", index_links::place(&list.owner), list.field);
            for (k, bytes) in elements.iter().enumerate() {
                let bytes = without_children(&list.child, bytes);
                unchecked += match from {
                    PasteFrom::ThisList => 0,
                    PasteFrom::ThisTag => entry_numbers(group, &place, &list.child, &bytes, Some(&list.field)),
                    PasteFrom::Elsewhere => entry_numbers(group, &place, &list.child, &bytes, None),
                };
                doc.write(TagWrite {
                    tag,
                    address: a + (n + k as u32) * size,
                    bytes,
                    label: format!("{} {}", list.child.name, n + k as u32),
                    merge: None,
                })?;
            }
            settle(doc, tag, &list, m, *at, &cmd.path)?;
        }
        // The elements keep their origins, so a Save says the new order as
        // `move` lines (`app/edit_lines.rs`), not as every field rewritten.
        Op::Move(order) => doc.reorder(tag, list.pair, &list.child, order, &format!("move elements of {}", cmd.path))?,
    }
    let renumbered = renumber(doc, tag, &cmd.path, &cmd.op, n)?;
    let count = doc.pair(tag, list.pair).map_or(0, |(c, _)| c);
    let made = fresh(&cmd.op, n);
    let mut index = (!made.is_empty()).then_some(made.start);
    let mut renumbered = renumbered;
    let mut sorted = false;
    // New entries of a list the game searches go where their names do.
    if let Some(was) = index {
        let now = self::list(doc, tag, &cmd.path)?;
        if let Some(order) = super::string_ids::search_order(doc, tag, &now) {
            index = order.iter().position(|&i| i == was).map(|i| i as u32);
            sorted = true;
            renumbered += run(doc, &Command { tag, path: cmd.path.clone(), op: Op::Move(order) })?.renumbered;
        }
    }
    Ok(Outcome {
        count,
        index,
        sorted,
        renumbered,
        copied,
        unchecked,
    })
}

/// `m` blank elements at the end of the list.
fn append(doc: &mut TagDoc, tag: TagId, list: &List, m: u32) -> Result<(), String> {
    (0..m).try_for_each(|_| doc.block_op(tag, list.pair, &list.child, &BlockOp::Add))
}

/// Put the last `m` elements, new to a list that had `list.count`, at `at`:
/// one write, however many there are.
fn settle(doc: &mut TagDoc, tag: TagId, list: &List, m: u32, at: u32, path: &str) -> Result<(), String> {
    let n = list.count;
    if at >= n {
        return Ok(());
    }
    let order: Vec<u32> = (0..at).chain(n..n + m).chain(at..n).collect();
    doc.reorder(tag, list.pair, &list.child, &order, &format!("move elements of {path}"))
}

/// An element's bytes with every nested list and data reference blank: a
/// pasted element does not share the copied one's.
fn without_children(layout: &Layout, bytes: &[u8]) -> Vec<u8> {
    let mut out = bytes.to_vec();
    for f in layout.fields.iter().filter(|f| matches!(f.kind, Kind::Block(_) | Kind::Data)) {
        let at = f.offset as usize;
        if let Some(pair) = out.get_mut(at..at + 8) {
            pair.fill(0);
        }
    }
    out
}

impl App {
    /// [`crate::app::Action::Structure`]: run a list command, one undo
    /// step, or say why not.
    pub(crate) fn run_structure(&mut self, cmd: Command) {
        if let Err(e) = self.structure(cmd) {
            self.error(e);
        }
    }

    /// Run a list command on the tags the Tags tool shows (the open map's
    /// or a browsed map's) as one undo step, through the edit gate: what the bar, the table and `tag.block.*` run.
    pub(crate) fn structure(&mut self, cmd: Command) -> Result<Outcome, String> {
        // Forge mode refuses tag edits, whoever asks (`app::forge_mode`).
        if self.forge_mode.on
            && let Some(why) = super::forge_mode::refusal(&crate::app::Action::Structure(cmd.clone()))
        {
            return Err(format!("Forge mode: {why}"));
        }
        let label = step_label(&list(self.shown_tags(), cmd.tag, &cmd.path)?, &cmd.op);
        let mut outcome = None;
        self.tag_step(label, |app| {
            outcome = Some(run(app.shown_tags_mut(), &cmd)?);
            Ok(())
        })?;
        outcome.ok_or_else(|| "the command made no change".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_head_counts_used_slots_and_room_even_when_full() {
        assert_eq!(count_words(0, 4), "0 of 4");
        assert_eq!(count_words(0, 0), "0 of 0");
        assert_eq!(count_words(1, 1), "1 of 1");
        assert_eq!(count_words(893, 2048), "893 of 2,048");
        assert_eq!(count_words(17, 17), "17 of 17");
        assert_eq!(count_words(18, 17), "18 elements");
        assert_eq!(thousands(19365), "19,365");
        assert_eq!(thousands(999), "999");
    }

    #[test]
    fn an_index_follows_its_element() {
        let rm = Op::Block(BlockOp::Remove(2));
        assert_eq!(remapped(&rm, 5, 1), Some(1));
        assert_eq!(remapped(&rm, 5, 2), None, "the element it named is gone");
        assert_eq!(remapped(&rm, 5, 4), Some(3));
        assert_eq!(remapped(&rm, 5, -1), Some(-1), "none stays none");
        assert_eq!(remapped(&rm, 5, 9), Some(9), "past the list stays");
        assert_eq!(remapped(&Op::Block(BlockOp::Insert(2)), 5, 2), Some(3));
        assert_eq!(remapped(&Op::Block(BlockOp::Duplicate(2)), 5, 2), Some(2));
        assert_eq!(remapped(&Op::Block(BlockOp::Duplicate(2)), 5, 3), Some(4));
        assert_eq!(remapped(&Op::Block(BlockOp::Clear), 5, 0), None);
        assert_eq!(remapped(&Op::Move(vec![2, 0, 1]), 3, 2), Some(0));
        assert_eq!(remapped(&Op::Move(vec![2, 0, 1]), 3, 0), Some(1));
    }

    #[test]
    fn an_index_follows_past_many_elements() {
        let rm = Op::Remove(vec![4, 1, 1]);
        assert_eq!([0, 1, 2, 4, 5].map(|v| remapped(&rm, 6, v)), [Some(0), None, Some(1), None, Some(3)]);
        // Copies of 0 and 2 go in together after 2.
        let copies = Op::Duplicate(vec![2, 0]);
        assert_eq!([0, 2, 3].map(|v| remapped(&copies, 5, v)), [Some(0), Some(2), Some(5)]);
        assert_eq!(remapped(&Op::Insert { at: 1, count: 3 }, 4, 1), Some(4));
        let paste = Op::Paste { at: 0, elements: vec![vec![], vec![]], from: PasteFrom::Elsewhere };
        assert_eq!(remapped(&paste, 4, 3), Some(5));
        assert_eq!(remapped(&paste, 4, -1), Some(-1));
        assert_eq!(entry_of("parts[12].value", "parts"), Some(12));
        assert_eq!(entry_of("parts_b[1].value", "parts"), None);
    }

    #[test]
    fn an_index_field_is_named_by_its_note() {
        let defs = "group test 0x8\n  0x0 i16 sound -- E index into sound_references\n  \
                    0x2 i16 other -- E an index the engine preloads\n  0x4 f32 weight\n";
        let mut d = tags::defs::Defs::default();
        d.parse_into("idx", defs).unwrap();
        let r = tags::registry::Registry::build(&tags::schema::Schema::default(), &d);
        let l = r.group(map::FourCC(*b"test")).unwrap();
        let names: Vec<_> = l.fields.iter().map(indexes).collect();
        assert_eq!(names, [Some("sound_references"), None, None]);
        assert_eq!(int_value(&[0xff, 0xff], true), -1);
        assert_eq!(int_value(&[0xff, 0xff], false), 0xffff);
        assert_eq!(encode(-1, 2), [0xff, 0xff]);
    }

    #[test]
    fn a_copy_says_what_it_copies() {
        assert_eq!(Copied::default().words(), None);
        let c = Copied { lists: 3, elements: 41, data: 0 };
        assert_eq!(c.words().as_deref(), Some("copies 3 lists, 41 elements"));
    }
}
